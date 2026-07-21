# 抖音爬虫开发计划（DOUYIN_PLAN）

> 2026-07-20：本文件保留历史阶段记录，不再继续堆叠验收细节。当前功能矩阵、命令与证据见
> `docs/douyin/ACCEPTANCE.md`；未解决问题见 `docs/douyin/KNOWN_ISSUES.md`；用户操作以 `README.md` 为准。
>
> 本轮结论：Phase 1–3 完成；Phase 4–5 的主链路完成但评论 COMPLETE 小样本仍缺；新增直接/批量视频与历史 task 批量、抖音专属 pacing、作者报告和 DOM 到底状态修复。2026-07-21 自动验收 30/30；二级回复零进展保护的真实复验待当前长任务自然结束后执行。
> 后续交互改进：视频确认页现会显示批次数、作者昵称/sec_user_id、状态、已存评论和链接；空输入强制重试；评论首批响应后输出估时，完成后输出实际耗时与吞吐率。2026-07-20 “卫生健康委员会”真实发现任务完成（171/171、API 到底）；证据与未解决问题继续维护在独立验收/问题文档。

> 创建：2026-07-03。规则：中文写计划与注释，代码与日志用英文；每阶段结束必须
> `cargo build` + `cargo test` 通过 + 一次真实运行验证，并在下方勾选记录证据。

## 0. 现状核实（已用工具验证，勿凭文档臆断）

- ✅ `src/scraper/douyin/` 已存在（mod/params/cdp/guard/actions/by_author_id/comments/storage/schema）。
- ✅ `main.rs` dispatch 已接通 `Douyin + ByAuthorId / ByKeyword`（by_keyword Phase 5 已实现）。
- ✅ `config.rs` 有 douyin 配置段；migrations 有三张 douyin 表。
- ✅ 可复用资产：`utils::smart_sleep`、`logln!/logerr!`、`init_*_schema`、
  weibo 的 CDP `EventResponseReceived` 监听模式、xhs/weibo 的 upsert 模式。

## 1. 总体架构（比 xhs/weibo 更干净的分层）

xhs/weibo 的问题：登录检测、CDP 监听、upsert 在每个平台里重复。抖音模块把
**可复用能力**下沉为平台内公共层，方便下一轮再抽到 `src/scraper/common/`：

```
src/scraper/douyin/
├── mod.rs            # 模块导出
├── params.rs         # URL 常量、endpoint path 常量、ID 归一化（aweme_id/sec_user_id 解析）
├── cdp.rs            # 【复用核心】CDP 响应收集器：先 arm 后动作；按 path 匹配；带缓冲 drain
├── guard.rs          # 【复用核心】风控/登录墙/验证码检测 + headed 等待 / headless fail-fast
├── actions.rs        # 【复用核心】浏览器动作原语：滚动容器、按文本点击、等待选择器
├── by_author_id.rs   # 流程 A：用户主页 → 作品列表 →（逐个）评论
├── by_keyword.rs     # 流程 B：搜索 → 视频 tab → aweme_id 列表 → 转流程 C
├── comments.rs       # 流程 C：直达视频评论采集（面板滚动、展开二级评论、失败重试≤3）
├── schema.rs         # SQLite diesel 表
├── schema_postgres.rs# Postgres diesel 表（如列类型无差异可省）
└── storage.rs        # upsert：author / video_raw / comment_raw + 状态机
```

数据表（沿用命名约定）：
- `douyin_douyinauthor(sec_user_id PK, uid, short_id, nickname, follower_count, …)`
- `douyin_douyinvideoraw(aweme_id PK, sec_user_id FK, url, desc, raw_json, status, task_id, updated_at)`
  - status: `ID_ONLY | RETRIEVED | COMMENTS_COMPLETE | COMMENTS_PARTIAL | COMMENTS_EMPTY | ERROR`
- `douyin_douyincommentraw(cid PK, aweme_id FK, parent_cid NULL, raw_json, updated_at)`

## 2. 分阶段任务（小步走，一次只做一阶段）

### Phase 1 — 骨架 + 配置 + 建表（不碰浏览器）✅ 2026-07-03 完成
- [x] `config.rs` 增加 `DouyinConfig/DouyinTaskConfig/DouyinByAuthorIdConfig/DouyinByKeywordConfig`
- [x] `config.toml.example` 增加 `[douyin.task.*]` 样例
- [x] migrations（sqlite + postgres）新增 douyin 三张表 + down.sql（`00000000000001_douyin`）
- [x] `douyin/{mod,params,schema,storage}.rs`（含单元测试：ID 归一化、path 匹配、存储生命周期）
  - 注：storage.rs 用 `define_backend_storage!` 宏生成 sqlite/postgres 两套同名函数，消除 xhs/weibo 式重复
  - 注：时间戳两后端统一 TEXT（沿用 xhs 单 schema 策略，不需要 schema_postgres.rs）
- [x] `main.rs` dispatch 接通 `Douyin + ByAuthorId / ByKeyword`（by_author_id/by_keyword 为 Phase 3/5 校验式 stub）
- 验收证据：`cargo build` + `cargo test`（6 个测试全绿）；真实运行
  `cargo run -- --platform douyin --task by-author-id --author-id <主页URL> --sqlite-path /tmp/dy_phase1.db`
  → dispatch 正确、URL 归一化成功、三张 douyin 表建成（sqlite3 .tables 验证），以清晰的 not-implemented 退出

### Phase 2 — 公共层 ✅ 2026-07-03 完成（cdp/guard/actions，10/10 测试，MCP 实地核对选择器有效）
- [x] CDP 收集器：先 arm 后动作；Network.getResponseBody（base64+分块解析）；drain/wait_for_path 带缓冲
- [x] 风控检测：URL 片段 + DOM + 登录墙；wait_until_clear 等人工带超时
- [x] 动作原语：js_string 注入安全、click_by_text、scroll_container 等

### Phase 3 — 流程 A（by_author_id：主页 + 作品列表）✅ 2026-07-07 全部完成（含登录动作 + 全量翻页验证）
- [x] 导航主页 → 登录弹窗处理 → 被动捕获 `/user/profile/other/` 和 `/aweme/post/`
- [x] 滚动翻页（max_cursor/has_more）→ 到底判定（文本 + has_more=0 双保险 + 空转轮数/硬上限双安全阀）
- [x] 落库 author + video_raw(ID_ONLY/RETRIEVED)；`storage::DbHandles` 双后端一次写入
- [x] main.rs 接入 `run_douyin_by_author_id_scraper`（浏览器启动 + 签名对齐 xhs/weibo）
- 验收证据（2026-07-04 真实运行，GEM鄧紫棋公开账号）：
  - `cargo build` 0 error；`cargo test` 12/12 绿（新增 parse_post_page / parse_author_profile 单测）
  - author 行完整：uid=85089670734, nickname=GEM鄧紫棋, follower_count≈4956w, aweme_count=519, raw_json 11KB
  - 21 条 video 全部 RETRIEVED，含 URL/desc/raw_json(40-68KB)
  - 未登录时滚动触发登录墙 → guard 停手等人工 300s → 超时干净退出（fail-fast 行为符合设计）
- ✅ 2026-07-07 翻页停滞修复（Phase 3 收尾，全量验证通过）：
  - 根因（MCP 实地核对）：抖音用户页 window/body 不滚动（body 高度=视口），真正滚动容器是
    `.route-scroll-container`（overflowY:auto）；旧代码 hover 到 `[data-e2e="user-post-list"]`
    几何中心（视口外）→ 滚轮没作用到正确容器 → 懒加载不触发
  - 修复：`actions::element_center` 改为取「可见部分」中心（与视口求交集，无交集返回 None）；
    新增 `actions::scroll_container_to_bottom`（人类滚轮循环滚到当前内容底部，带无进展检测）；
    flow A 改用 `.route-scroll-container` + 每轮滚到底策略
  - 验证证据：真实运行 GEM 账号 **524/519 条全部 RETRIEVED**（多出为置顶/新发），
    `has_more=false` + 「暂时没有更多了」双判定命中后干净退出；登录态复用成功（免扫码，
    "Login state OK (sessionid cookie present)"）；`cargo build` 0 error、12/12 测试绿
- ✅ 2026-07-07 登录动作落地（Phase 3 补充）：
  - `guard::is_logged_in / ensure_logged_in`：用 CDP 读 httpOnly `sessionid` cookie 判登录态，
    未登录时提示扫码并轮询等待（≤300s）；接入 flow A（goto 后、采集前）
  - `[douyin].browser_profile` 配置 + `--browser-profile` CLI 覆盖：持久化 user_data_dir，
    登录态跨次运行保留；启动前 SingletonLock 预检（存活进程拒启，陈旧锁自动清理）
  - 真实验证：未登录检测→提示扫码→25s 后检到 sessionid→继续采集；突破之前 21 条登录墙（57 条）
- 修复记录：review 发现 has_more 对多条缓冲响应做 AND 可能被旧响应误停翻页 → 改为按到达顺序、最新一条为准

### Phase 4 — 流程 C（评论采集，最难）🟡 真实运行已完成（PARTIAL，待跟进缺口）
- [x] ID 归一化 5 种输入格式；导航前 arm collector（`params.rs` + `comments.rs`）
- [x] 评论面板打开/滚动/`cursor` 翻页；二级评论「展开→展开更多→收起」状态机；toast 失败重试≤3
  - `actions::click_by_text_regex` / `scroll_into_view_by_text_regex` 已加
  - `by_author_id` 已串联：翻页结束后逐视频调 `comments::task_collect_comments`
- [x] 完成状态判定：持久化一级数 ≥ API total 且无失败展开才 `COMMENTS_COMPLETE`（修 P1）
- [x] 单元测试：`cargo test` 15/15 绿（含 comment list/reply 解析 3 测）
- [x] **真实运行验收（2026-07-12）**：作者「郑州人民医院」
  `MS4wLjABAAAA-mrdr7tOiMnto9z0G4FSGtJoDDGk_u-EU_IJNcxUm_fGKuuenWqOtOVeEnC2hsOc`
  （aweme_count=954，全量过重 → 单视频白名单）
  - aweme_id=`7563928308297321754`；UI/API total=1205
  - 结果：primary=709 + reply=21（DB 730）→ **`COMMENTS_PARTIAL`**
  - `has_more=false` 提前到底，但持久化一级数 < expected；`failed_expands=0`
  - 耗时约 **3.7 min**（单视频）；DB `/tmp/dy_phase4_simple2.db`；log `/tmp/dy_phase4_simple2.log`
  - 状态机行为正确（不足标 PARTIAL）；**缺口**：为何 API 报 has_more=0 却只拿到 ~59% 一级评论
    → 记入 Phase 4 跟进 / Phase 5 前可查（过滤评论、cursor、或 total 含二级）
- [ ] 可选跟进：已跑 `total=38` 小样本（18 一级 + 5 回复，11.5 秒），仍因分页提前结束为 `COMMENTS_PARTIAL`；继续寻找 `COMMENTS_COMPLETE` 对照样本

### Phase 5 — 流程 B（by_keyword）+ 收尾 🟡 B 已验收，C 串联已验证，COMPLETE 对照样本待补
- [x] **5.1 MCP 核对选择器**（2026-07-12）：`searchbar-input`、`searchbar-button`、
  `.route-scroll-container`（多实例，取 scrollHeight 最大者）、`/aweme/v1/web/search/item/` 字段
- [x] **5.2 实现 `by_keyword.rs`**：jingxuan → 登录/风控 → arm → 搜索 → 视频 tab → CDP 翻页落库
  - 翻页根因修复：页面存在多个 `.route-scroll-container`，`querySelector` 会命中空壳容器误判已到底；
    新增 `actions::scroll_search_for_more` 选 scrollHeight 最大容器 + 末条视频 scrollIntoView
- [x] **5.3 串联流程 C**：`restrict_to_post_ids` 白名单；搜索未命中时占位 video 行（修 FK）
- [x] **5.4 main.rs 浏览器启动**：对齐 `by_author_id`（profile、SingletonLock）
- [x] **5.5 验收（部分）**：关键词「深圳卫健委」
  - id_only：`/tmp/dy_phase5_scroll3.db` **326 条** RETRIEVED/ID_ONLY（翻页至 has_more=0）
  - B→C：`restrict_to_post-ids=7473036730254331176` 首轮即命中并停手；评论 UI total=7176（过大，采集中止）
  - `cargo build` 0 error；`cargo test` **17/17** 绿
- [ ] **5.5 补完**：找评论 ≤100 的视频打出 `COMMENTS_COMPLETE` 对照样本
- [ ] **5.6 收尾**：评估 `cdp/guard/actions` 上移 `scraper/common/`；更新 reference 中过时选择器

### Phase 5.5 — 账号库 / 批量编排 / CLI（**延后**，不阻塞 Phase 4/5）
> 决策（2026-07-12）：「搜卫生发现 UID」依赖 Phase 5 搜索流程，勿提前重复造轮子；
> 「按库批量跑 / 交互选模式」在 Phase 5 完成后再落地。

- [ ] `douyin_author_watchlist` 表（tag/source/enabled/last_run）
- [ ] `discover-authors`：搜索 →「用户」Tab → CDP 落库 watchlist
- [ ] `by-author-batch`：按 tag 循环现有 flow A+C
- [x] `cargo run -- douyin` 交互式菜单：创作者主页/分享 URL 或关键词；保留原 CLI 参数兼容
- [x] 方向键选择 + 运行前确认 + 关键词采集进度计数
- [x] 交互任务自动 `task_id`，生成 `reports/douyin/<task-id>.md` 核对报告
- [ ] 可选：`--author-list-file` / 逗号多 ID

### 2026-07-12 工作流审计修复

- [x] 风控/guard 错误不再被单视频捕获后继续整批，保证阻断后立即停止操作
- [x] CDP 响应 body 按事件顺序读取，避免并发就绪乱序导致 `has_more` 回退
- [x] 刷新视频元数据时保留 `COMMENTS_*` / `ERROR` 状态，不再回退为 `RETRIEVED`
- [x] 修复单独 `--browser-profile` override 被静默忽略
- [ ] 验收：`cargo build` + `cargo test` + 真实抖音运行证据
  - 2026-07-12：`cargo build` 通过，`cargo test` 20/20 通过；交互菜单实际终端验证通过。
  - 真实搜索运行已成功启动 Chrome 并导航抖音，停在首次登录二维码；未扫码，因此不标记数据采集验收完成。
  - 2026-07-13：方向键切换到“关键词”、输入、默认选项和取消确认均已在真实 TTY 验证。
  - 数据库核验：`data.db` 第二时间窗恰好 206 个唯一视频/186 个作者，无重复、无外键损坏；因旧任务 `task_id` 和关键词未保存，只能与用户报告的 206 高度匹配，不能严格归因。
  - 真实关键词验证：“卫生” 291/291；“卫健委” 335/335（新增/标记 266，历史重合 69），均到 `has_more=false`。
  - 深圳卫健委主页 profile API：`aweme_count=227`；白名单早停核验 1/1 命中。

### 速度分析（2026-07-07，by_author_id + 评论全链路偏慢）

| 因素 | 类型 | 量级 | 说明 |
|------|------|------|------|
| `smart_sleep()` | **风控 pacing** | 期望 **~5.7s/次**（90%×1–5s + 10%×30s） | 翻页每轮、评论每轮滚动、每条「展开更多」、视频间均调用；**全作者+评论时占主导** |
| `scroll_container_to_bottom` 400ms/步 | 功能必要 | 每翻页轮最多 20 步 ≈ **8s** | 懒加载触底，非纯抖动；用户页主滚动瓶颈次之 |
| `wait_for_path` 8s/6s 超时 | 网络等待上限 | 响应到达即返回 | 正常网络下不是固定开销 |
| `click_human` / `scroll_human` | **风控** | 数百 ms/次 | chaser 模拟真人轨迹，展开二级评论时累积明显 |
| 每视频 `goto` 直达页 | 架构 | 数秒/视频 | 524 视频 ≈ 数十分钟纯导航 |
| `guard::ensure_*` 轮询 | 风控 | 仅阻塞/未登录时 | 正常登录态可忽略 |

**结论**：慢的主因是 **`smart_sleep` 全局风控 pacing**（继承 xhs），其次才是翻页触底滚轮与逐视频导航。
`scroll_container_to_bottom` 的 400ms 是功能性等待，不宜砍掉，可微调步数。
**Phase 5 前可选优化**（不阻塞开发）：为 douyin 增加 `[douyin].pacing` 配置，区分
`between_actions`（短，300–800ms）与 `between_videos`（长，保留 smart_sleep 或降概率）；
评论滚动在已收到 CDP 响应后用短 sleep 替代 smart_sleep。

### 每次修复后
- [ ] 用 cheap 模型（subagent）产出「变更说明 + 伪代码讲解」给用户

## 3. 风险与决策记录

- chaser-oxide 0.1.1 的 API 面较小：滚动/点击/事件监听能力以 weibo/get_user_info.rs
  已验证的用法为准，遇到缺口先小实验再定方案。
- 抖音选择器易变：实现前用 chrome-devtools MCP 现场核对，不直接信 reference 文档。
- 登录：首次运行需人工扫码（headed），browser_profile 持久化；MCP 调试与 scraper
  不可共用 profile。
