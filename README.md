# Social Media Scraper (Chaser Oxide)

Rust-based social media scraper using `chaser-oxide`.

## Features
- CLI-only entrypoint (no GUI).
- Config-file driven tasks.
- Inline CLI args that override matching config values.
- Xiaohongshu:
  - `by_author_id`
  - `by_keyword`
- Weibo:
  - `by_author_id`
  - `get_author_information`
- Douyin:
  - creator profile/share URL or `sec_user_id`
  - keyword search
  - one video, pasted video batch, or a batch saved by an earlier task

## Prerequisites
- Rust toolchain (edition 2024).
- PostgreSQL or SQLite (depending on your config).
- A `config.toml` file (optional if you provide full inline args).

## Setup
1. Copy and edit config:

```bash
cp config.toml.example config.toml
```

2. Build:

```bash
cargo build
```

`config.toml` uses `[database] backend = "sqlite" | "postgresql"`.
If `[database]` or `backend` is missing, SQLite is used by default.

## Usage
Start the interactive Douyin menu (use arrow keys and Enter; metadata-only is the safe default):

```bash
cargo run -- douyin
```

### 交互菜单图解

```mermaid
flowchart TD
    A["cargo run -- douyin"] --> B{"Choose Douyin mode"}
    B -->|"Option 1"| C["创作者主页 / 分享链接 / sec_user_id"]
    B -->|"Option 2"| D["搜索关键词"]
    B -->|"Option 3"| V["一个或多个视频 ID / URL"]
    B -->|"Option 4"| R["读取历史 task_id 的视频批次"]
    B -->|"Option 5"| Q["按昵称筛选健康类作者队列"]
    C --> E{"Metadata only?"}
    D --> E
    V --> G
    R --> G
    Q --> E
    E -->|"Yes（默认）"| F["只存视频 ID、作者 ID、URL\n快，适合先建立样本框"]
    E -->|"No"| G["先存视频，再逐条采集评论\n很慢，大账号可能运行数小时"]
    F --> H{"Start this task?"}
    G --> H
    H -->|"Yes"| I["启动 Chrome、检查登录/风控、开始采集"]
    H -->|"No"| J["取消，不启动浏览器、不写入任务数据"]
    I --> K["data.db + reports/douyin/<task-id>.md"]
```

| 选项 | 需要输入 | 它会做什么 | 不会做什么 | 适用情况 |
|---|---|---|---|---|
| Option 1: Creator | 作者主页/分享链接或 `sec_user_id` | 翻页获取该作者能看到的所有视频 | 不会自动轮询多个作者 | 依次采集深圳、广州等单个卫健委账号 |
| Option 2: Keyword | 关键词 | 采集抖音搜索视频 Tab 的翻页结果 | 不保证等于抖音全站理论总数 | “卫生”“卫健委”等主题样本 |
| Option 3: Videos | 一个或多个视频 ID/URL | 直接逐条采集评论并入库 | 不先做关键词全量搜索 | 已知视频的单条/小批量深采 |
| Option 4: Earlier task | 历史 `task_id` | 读取该任务已保存的视频并批量采评论 | 不重新搜索关键词 | 先发现、后深采 |
| Option 5: Nickname-matched health creators | 按昵称关键词从数据库多选健康类作者 | 同一浏览器逐作者运行，每位结束后询问是否继续 | 任一作者失败后不会盲目跳到下一个 | 深圳、郑州、洛阳卫健委顺序巡检 |
| Metadata only = Yes | 无 | 写入 ID、URL和任务关联 | 不采集详情和评论 | 先评估样本量，推荐第一次用 |
| Metadata only = No | 无 | 继续进入每个视频的评论流程 | 不会快速完成大账号 | 已缩小样本后的深度采集 |

### 依次采集单个卫健委账号

1. 先在抖音确认账号主页，复制主页链接。
2. 运行 `cargo run -- douyin`，用方向键选择 Option 1。
3. 粘贴主页链接。
4. 第一次选择 metadata-only = Yes，先核对作品数。
5. 查看该任务的 `observed_count` / `db_count`，再决定是否采评论。
6. 换下一个卫健委主页重复上述步骤。

也可以直接选择 Option 5。它按昵称包含“卫健委 / 卫生健康 / 医院 / 疾控 / 卫生监督”从当前数据库启发式筛选，不是人工审核 watchlist，可能包含医院账号或遗漏昵称不同的健康账号。2026-07-20 真实搜索后，正式库会列出郑州卫健委（2,650 条已存视频）、深圳卫健委（76）、洛阳卫健委（9）、文昌市卫生健康委员会（5）、营口市卫生健康委员会（4）、郑州疾控卫监小姐姐（2）和山西省卫生健康委发展研究中心（1）；按空格多选、回车确认。程序为每位作者生成独立 task ID，完成一位后显示下一位并询问是否继续。建议第一轮保持 `metadata_only=Yes`，先刷新作品清单；不要未经筛选就对多个大账号的所有视频采集评论。

推荐下一步直接运行：

```bash
cargo run -- douyin
```

然后选择 `Nickname-matched health creators, one at a time`，用空格只勾选本批想跑的作者（建议先选文昌、营口、山西三个新增账号），并保持 `metadata_only=Yes`。如果目标是继续深圳单视频评论，不要选择作者队列的深采模式；选择 `One or more video IDs/URLs`，输入 `7589230782627974419`。作者队列选择 `metadata_only=No` 时会额外给出高成本警告，默认不继续。

目前已识别的“深圳卫健委”账号显示 `aweme_count=227`。数据库中的
`douyin-shenzhen-health-profile-audit-20260713` 只关联 1 条，它是限定单视频的验证，
不是完整的 227 条作者全量验收。

Before launch the menu shows a task summary and asks for confirmation. Keyword runs display a
live unique-video counter. All Douyin modes receive a traceable task ID and write a reconciliation
report to `reports/douyin/<task-id>.md`.

### Douyin task IDs and run lookup

Do not confuse these two identifiers:

- **Video ID / `aweme_id`**: assigned by Douyin, usually a long numeric string such as
  `7473036730254331176`. The scraper must preserve it and must not replace it with a date.
- **Task ID / `task_id`**: assigned by this program to identify one collection run.

Every Douyin run receives a task ID automatically, including config-only, legacy flags, and the
interactive menu. The current implementation has two closely related formats:

```text
# Interactive positional shortcut (`cargo run -- douyin`)
douyin-keyword-20260713-041530-12345
douyin-author-20260713-042100-12346

# Config / legacy flag path
douyin-by-keyword-20260713-041530-12345
douyin-by-author-id-20260713-042100-12346
```

Components are: platform + task type + UTC `YYYYMMDD-HHMMSS` + operating-system process ID.
The process ID prevents collisions when two runs start in the same second. The `keyword` versus
`by-keyword` inconsistency is known; it is documented here instead of silently changing existing
experiment identifiers. A future naming migration should choose one format and keep aliases for
old IDs.

For a stable experiment name, override it explicitly. Task IDs must be unique; reusing one means
continuing/updating the same logical run:

```bash
cargo run -- douyin \
  --task by-keyword \
  --keyword '卫生' \
  --id-only true \
  --task-id health-search-20260713
```

The default SQLite database is `./data.db`. Override it with `--sqlite-path <path>`. Inspect runs:

```bash
sqlite3 -header -column data.db \
  "SELECT task_id,mode,input_value,status,observed_count,db_count,started_at,finished_at
   FROM douyin_douyinscraperun ORDER BY started_at DESC;"

sqlite3 -header -column data.db \
  "SELECT rv.task_id,COUNT(*) AS videos
   FROM douyin_douyinscraperunvideo rv
   GROUP BY rv.task_id ORDER BY videos DESC;"
```

`douyin_douyinscraperunvideo` preserves per-run membership even when the same video appears in
later searches. The `task_id` column on `douyin_douyinvideoraw` is retained for compatibility and
represents the latest run that refreshed that video; use the association table for historical work.

### Reruns and resume behavior

Storage upserts are idempotent: rerunning a task does not create duplicate video/comment primary
keys, and `COMMENTS_COMPLETE` is not downgraded. `COMMENTS_EMPTY` may upgrade when a video later
receives comments. However, browser pagination currently
starts from the first page again. This is safe rerun/deduplication, not a full cursor checkpoint.
A catchable `by-video` failure is recorded as `FAILED`; a force-killed process or an interrupted
author/keyword run may still remain `RUNNING`. Reuse its task ID to keep the same run membership,
but expect the browser to replay earlier pages before reaching new data.

For an interrupted comment batch, put the interrupted video first and add `--skip-partial` so the
source task contributes only videos that were not previously attempted. Existing comments are
upserted by `cid`, so restarting the interrupted video does not duplicate its saved rows:

```bash
cargo run -- douyin \
  --task by-video \
  --video '<interrupted-aweme-id>' \
  --source-task-id '<interrupted-task-id>' \
  --skip-partial \
  --task-id '<new-resume-task-id>'
```

Without `--skip-partial`, a source task intentionally includes `COMMENTS_PARTIAL` videos for a full
retry. With it, those already-attempted videos are skipped; the explicit `--video` remains first.

Menu option 1 collects every discoverable video from one creator profile. Option 5 provides a
session-only queue for creators matched from the current database by nickname. A persistent,
manually curated watchlist with tags, enable/disable state, and scheduling is not implemented yet.

### SQLite table map and naming

`data.db` currently contains 11 tables: 9 platform-domain tables, one legacy shared user table,
and one Diesel migration metadata table.

| Table | Rows checked 2026-07-20 | Purpose | Naming assessment |
|---|---:|---|---|
| `__diesel_schema_migrations` | 3 | Records applied migrations | Framework-owned; keep |
| `auth_user` | 0 | Legacy handler/user foreign key target | Legacy and currently unused |
| `xhs_xhsauthor` | 0 | Xiaohongshu authors | Historical Django `{app}_{model}` style |
| `xhs_xhspostraw` | 0 | Xiaohongshu raw posts | Historical style |
| `weibo_weiboauthor` | 1 | Weibo authors | Historical style |
| `weibo_weibopostraw` | 0 | Weibo raw posts | Historical style |
| `douyin_douyinauthor` | 639 | Douyin authors/placeholders | Platform name is repeated |
| `douyin_douyinvideoraw` | 3,685 | Canonical video records | Platform name is repeated |
| `douyin_douyincommentraw` | 2,852 | Canonical comment records | Platform name is repeated |
| `douyin_douyinscraperun` | 11 | One row per collection run | New run tracking |
| `douyin_douyinscraperunvideo` | 3,404 | Many-to-many run/video membership | New provenance tracking |

2026-07-20 最新重复性核对：3,685 个视频没有重复 `aweme_id`、重复 URL 或重复的 task-video 组合；41 个视频正常出现在多个重跑/历史任务中。当前有 3,664 条缺少 description，已取得描述的21条没有完全相同文本。正式库2,852条评论以 `cid` 主键去重；相同短文本不等于重复入库。

The repetition (`douyin_douyin...`) comes from an older Django-style `{app}_{model}` convention,
not from a current business requirement. A clearer future schema would be `douyin_authors`,
`douyin_videos`, `douyin_comments`, `douyin_runs`, and `douyin_run_videos`. Renaming is deliberately
deferred because it requires coordinated SQLite/PostgreSQL migrations and compatibility handling.

The same shortcut is scriptable without prompts:

```bash
cargo run -- douyin --task by-author-id --author-id '<creator-profile-url>' --id-only true
cargo run -- douyin --task by-keyword --keyword '公共卫生' --id-only true
cargo run -- douyin --task by-video --video '7657110996686867722'
cargo run -- douyin --task by-video \
  --video 'https://www.douyin.com/video/7657110996686867722,7657110996686867723'
cargo run -- douyin --task by-video --source-task-id health-search-20260720
```

### 推荐的“先发现、后批量深采”工作流

第一步只搜索并保存候选视频，不采评论：

```bash
cargo run -- douyin \
  --task by-keyword \
  --keyword '卫生' \
  --id-only true \
  --task-id health-search-20260720
```

第二步核对该任务的视频链接：

```bash
sqlite3 -header -column data.db \
  "SELECT v.aweme_id,v.url,v.description,v.status
   FROM douyin_douyinscraperunvideo rv
   JOIN douyin_douyinvideoraw v ON v.aweme_id=rv.aweme_id
   WHERE rv.task_id='health-search-20260720'
   ORDER BY rv.captured_at;"
```

第三步在下一次运行中从历史任务直接批量采评论：

```bash
cargo run -- douyin \
  --task by-video \
  --source-task-id health-search-20260720 \
  --task-id health-comments-20260720
```

也可以运行 `cargo run -- douyin`，在菜单中选择 “Videos saved by an earlier task ID”。
建议先用少量视频做深采；关键词结果可能有数百条，评论全量采集会自然需要较长时间。

### 视频、作者与访问方式

`by-video` 会按确认页列出的顺序，直接访问规范化后的
`https://www.douyin.com/video/<aweme_id>`，不会先执行关键词搜索。确认页会显示数据库中已知的作者昵称、`sec_user_id`、状态和已存评论数。

- 从关键词任务选中的视频通常已经带作者关系。
- 第一次粘贴、数据库从未见过的链接会显示 `Unknown author`。
- 如果必须明确限定“某作者的某条视频”，使用作者模式加视频白名单：

```bash
cargo run -- douyin \
  --task by-author-id \
  --author-id '<作者主页URL或sec_user_id>' \
  --id-only false \
  --restrict-to-post-ids '<视频ID或URL>'
```

现有“卫健委”关键词任务中的示例关系包括：

| 作者 | 视频 ID |
|---|---|
| 深圳卫健委 | `7589230782627974419` |
| 郑州卫健委 | `7499307796115098917` |
| 人民网 | `7300868221874244901` |
| 第一财经 | `7487122910016965915` |
| 新华网 | `7583693503666949412` |

### 评论采集耗时估算

目前有一个可核实的历史样本：实际保存 730 条评论约 3.7 分钟，约 197 条/分钟；该视频最终是 `COMMENTS_PARTIAL`，不是完整性对照样本。程序显示的评论量和估时按 API 报告的**一级评论 total**计算，不包含尚未知晓的二级回复：每个视频固定 15–30 秒用于导航/打开评论区，再按每条一级评论 0.25–0.75 秒估算。二级评论很多、连续 8/6 秒空转、验证码或网络波动会超出上限。

| 单视频评论量 | 规划区间 |
|---:|---:|
| 100 | 约 1–2 分钟 |
| 500 | 约 3–7 分钟 |
| 730 | 约 4–10 分钟（历史实测 3.7 分钟） |
| 1,000 | 约 5–13 分钟 |
| 2,000 | 约 9–26 分钟 |
| 5,000 | 约 22–63 分钟 |

视频之间默认只等待 2–5 秒，没有固定 1.5 分钟等待。登录或验证码的 300 秒等待只在阻塞时发生。每个视频收到第一批评论响应后，终端会打印该视频的预计区间；结束时会打印实际耗时与 comments/min，便于逐步形成你自己账号和网络环境下的平均数。

2026-07-20 的真实运行补充了两个观测：

- 深圳卫健委 `7589230782627974419`：API/UI 一级评论约 5,594；长任务累计保存 3,848 条后因浏览器控制请求超时退出，未冒充完成。运行中可见约 300–420 条/分钟的稳定净增长，也出现过约 90 秒的回复展开长尾空转。
- 同视频诊断复跑：812 秒正常到达 `has_more=false`，本轮捕获 2,725 条一级 + 1,398 条回复；多轮并集为 2,727 条一级 + 1,401 条回复，共 4,128 条。仍明显少于 API total，说明主要缺口来自平台 total/分页口径，而不是上次超时。
- 郑州卫健委 `7499307796115098917`：API/UI 显示 38 条；程序运行 11.5 秒后正常到底，保存 18 条一级评论和 5 条回复，120.3 条/分钟。由于分页提前 `has_more=false`，正确标记为 `COMMENTS_PARTIAL`。

因此，规划批次时可以先按“每 1,000 条 API 一级评论约 5–13 分钟”预留，再给回复密集视频和页面长尾增加余量。批量深采前先在确认页选择 1–3 条视频试跑，通常比直接提交数百条更可控。

`Request timed out` 来自 `chaser-oxide` 的单条 Chrome DevTools 控制请求（默认 30 秒），不是命令行输入超时，也不是评论响应的 6/8 秒等待。动作级错误现在会记录视频轮次、回复展开/到底检测/滚动阶段，并继续细分到 DOM 查询、模拟点击、鼠标移动或滚轮；在确定具体动作前不盲目重放非幂等点击或滚动。

2026-07-20 郑州现场复跑进一步确认：热门视频 `7577320386167003113` 在331.2秒后由最后一页明确返回 `has_more=false`，本轮稳定得到1,860条一级评论（上轮1,859），未命中5轮空转或500轮硬上限。这支持“平台 total 与当前可分页/可见集合口径不同”的解释，但尚不能区分过滤、折叠、删除或权限。作者主页另一次纯元数据复跑在5个外层滚动轮次、4分01秒内捕获2,650/2,653条作品并由 API/DOM 到底；中途 Chrome 曾显示“页面无响应”，但网络响应持续入库。详见 `docs/douyin/DIAGNOSIS_20260720.md`。

`COMPLETE_WITH_PARTIALS` 表示任务流程已正常走完，但至少一个视频的评论仍为 `COMMENTS_PARTIAL/ERROR`；它不是“数据已经全部采完”。作者、指定视频和关键词深采报告都会附上评论停止原因与滚动轮数。

### 抖音节奏配置

默认页面内动作随机等待 0.8–1.8 秒，视频之间随机等待 2–5 秒。登录/验证码最多等待 300 秒只在确实阻塞时触发，不是正常翻页延迟。

SQLite 已启用 WAL，程序连接在短暂锁竞争时最多等待 30 秒，显著降低短时只读进度查询阻塞采集的概率；仍应避免外部长期事务或写操作。异常后的重跑会按评论主键去重，但目前仍会从第一页重放，尚未保存分页 cursor 断点。

```toml
[douyin.pacing]
action_min_ms = 800
action_max_ms = 1800
video_min_ms = 2000
video_max_ms = 5000
```

Run with config only:

```bash
cargo run
```

Show all CLI options:

```bash
cargo run -- --help
```

Use config file from custom path:

```bash
cargo run -- --config ./config.toml
```

Override config inline (inline wins):

```bash
cargo run -- \
  --platform xhs \
  --task by-author-id \
  --author-id 593772c66a6a69655182df72 \
  --id-only true \
  --task-id demo-001
```

Override DB backend inline:

```bash
cargo run -- \
  --db-backend sqlite \
  --sqlite-path data.db
```

## Notes
- Inline CLI args only override matching fields; unspecified fields still come from config.
- For task-specific inline args (`--author-id`, `--keyword`, etc.), platform/task must be resolvable from config or provided inline.
- Scraping requires an authenticated session; browser login/captcha completion may be required.
