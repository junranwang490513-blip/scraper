# 抖音爬虫完整操作指南（AI Agent 参考）

> **整合来源**: `openspec/DOUYIN_WORKFLOW.md` + `Workflow.md` + `Workflow-search.md`
> **最后验证**: 2026-06-30（Chrome DevTools MCP + 一次 live direct-video run）
> **适用对象**: 编写/维护 `src/scraper/douyin/` 的 AI agent 和人类开发者

---

## 0. 核心原则（AI Agent 必读）

1. **浏览器行为驱动**: 永远不要在 Rust 中直接发起抖音 HTTP 请求（`fetch` / `reqwest` / `ureq` / `hyper` / 手工签名）。所有页面行为（导航、点击、滚动、输入）必须通过 `chaser-oxide` 在真实浏览器里完成。
2. **CDP 被动观测**: 数据采集通过被动监听浏览器触发的 CDP `EventResponseReceived` 完成，不做主动拦截或伪造请求。
3. **多策略选择器**: 抖音 DOM 频繁变动，优先使用 `data-e2e` 属性，回退到 `aria-label` 和 class 模式，最后才是可见文本。
4. **登录态**: 必须使用已登录的持久化 `browser_profile`。首次运行需人工扫码登录。
5. **风控第一**: 遇到验证码/滑块立即停止滚动和点击，作为阻塞状态处理（见第 9 节）。
6. **Profile 锁**: 一个 `browser_profile` 只能被一个 Chrome 进程使用。`SingletonLock` 存在时 Chaser 会直接 abort（见第 10 节）。

---

## 1. 三大任务流程总览

真实人类操作抖音有三种入口，按操作顺序如下：

| 流程 | 入口 | 用途 | 对应模块 |
|---|---|---|---|
| **A. 按用户主页采集** | 用户主页 URL | 采集某作者所有作品 + 评论 | `by_author_id.rs` |
| **B. 按关键词搜索采集** | 搜索页 | 搜索关键词 → 视频 → 评论 | `by_author_id.rs`（搜索分支） |
| **C. 直达视频采集评论** | `/video/<aweme_id>` | 只采指定视频的评论 | `by_author_id.rs`（direct-url 分支） |

> 流程 B 和 C 可串联：搜索得到 `aweme_id` 列表后，逐个走流程 C 采集评论。

---

## 2. 流程 A — 按用户主页采集

### A.0 目标 URL

```
https://www.douyin.com/user/<sec_user_id>?from_tab_name=main
```

示例（脱敏）：`https://www.douyin.com/user/MS4wLjABAAAA...?from_tab_name=main`

### A.1 Step 1 — 进入用户主页，处理登录弹窗

**操作**: 导航到用户主页 URL。

**DOM — 登录弹窗**（首次或未登录时出现）：

```html
<div id="login-panel-new" class="BGmBK6_i" data-bytereplay-mask="strict">
  <div id="douyin-login-new-id" class="douyin_login_new_class">
    <article id="douyin_login_comp_flat_panel" class="m6l1QidV">
      <!-- 扫码登录二维码图片 -->
      <div class="mV5mWhEp">登录后免费畅享高清视频</div>
    </article>
  </div>
</div>
```

> **AI Agent 注意**: headed 模式下等待人工扫码；headless 模式下检测到此弹窗应 fail fast，提示用户用 headed 模式预热 profile。

**网络请求 1 — 用户基本信息**（CDP 被动捕获）：

| 字段 | 值 |
|---|---|
| Method | GET |
| Path | `/aweme/v1/web/user/profile/other/` |
| 关键 query | `sec_user_id`, `device_platform=webapp`, `aid=6383`, `channel=channel_pc_web` |
| 响应字段 | `user.uid`, `user.short_id`, `user.nickname`, `user.follower_count` 等 |

> 签名参数（无需构造，浏览器自动生成）：`msToken`, `a_bogus`, `verifyFp`, `fp`, `uifid`。

**网络请求 2 — 用户作品列表（第一页）**（CDP 被动捕获）：

| 字段 | 值 |
|---|---|
| Method | GET |
| Path | `/aweme/v1/web/aweme/post/` |
| 关键 query | `sec_user_id`, `max_cursor=0`, `count=18`, `from_user_page=1`, `publish_video_strategy_type=2` |
| 响应字段 | `aweme_list[].aweme_id`, `aweme_list[].desc`, `max_cursor`, `has_more` |

### A.2 Step 2 — 向下滚动加载更多作品

**操作**: 在用户主页容器内向下滚动，触发下一页请求。

**滚动目标**: 用户主页的视频网格区域（非整页）。

**翻页机制**: `max_cursor` 取上一页响应中的 `max_cursor` 值，`has_more=1` 表示还有更多。

### A.3 Step 3 — 判断是否到底

**DOM — 到底标志**：

| 文字 | 选择器 |
|---|---|
| `暂时没有更多了` | `div.gqga5U3W div.E5QmyeTo`（文本匹配） |

> **AI Agent 注意**: 也应检查 CDP 响应中 `has_more=0` 作为辅助判断。

### A.4 Step 4 — 回到顶部，点击第一个视频卡片

**DOM — 视频卡片**：

```html
<li class="wqW3g_Kl WPzYSlFQ OguQAD1e">
  <div>
    <a href="/video/7172213253362240768"
       class="uz1VJwFY TyuBARdT IdxE71f8"
       target="_blank" rel="noopener noreferrer">
      <div class="XNarezzx">
        <div class="RYJmZORF">
          <div class="oyfanDG1 CEHfUK3A">
            <img src="...cover..." alt="xxx于xxx发布的作品" class="">
          </div>
        </div>
        <span class="uWre3Wbh author-card-user-video-like">
          <span class="BgCg_ebQ">2</span>  <!-- 点赞数 -->
        </span>
      </div>
    </a>
  </div>
</li>
```

**提取 `aweme_id`**: 从 `a[href*="/video/"]` 的 href 中解析数字 ID。

> **关键**: 进入视频后会进入"作品浏览模式"（feed 模式），可左右切换视频。

---

## 3. 流程 B — 按关键词搜索采集

### B.0 入口页面

```
https://www.douyin.com/jingxuan
```

### B.1 Step 1 — 输入关键词并搜索

**操作**: 在搜索框输入关键词 → 点击搜索按钮。

**DOM — 搜索框（输入前）**：

```html
<div class="iCDB_of9">
  <input class="nFS1CWLB gtI_hMzb"
         data-e2e="searchbar-input"
         type="text" maxlength="100"
         placeholder="搜索你感兴趣的内容" value="">
</div>
```

**DOM — 搜索框（输入后，出现清除按钮）**：

```html
<div class="iCDB_of9">
  <div class="KOrzkOHU" data-e2e="clear-search">
    <svg>...</svg>  <!-- X 图标 -->
  </div>
  <input class="nFS1CWLB bqJUg8du"
         data-e2e="searchbar-input"
         type="text" maxlength="100"
         placeholder="搜索你感兴趣的内容" value="深圳卫健委">
</div>
```

**DOM — 搜索按钮**：

```html
<button class="RbLVeNBd G6qNrvpC"
        data-e2e="searchbar-button" type="button">
  <svg>...</svg>  <!-- 放大镜图标 -->
  <span class="btn-title">搜索</span>
</button>
```

**关键选择器**:

| 元素 | 选择器 |
|---|---|
| 搜索输入框 | `input[data-e2e="searchbar-input"]` |
| 搜索按钮 | `button[data-e2e="searchbar-button"]` |
| 清除按钮 | `[data-e2e="clear-search"]` |

> 也可以在输入后直接按 Enter 提交。

### B.2 Step 2 — 综合搜索结果页

**搜索后 URL**（已验证 2026-06-30）：

```
https://www.douyin.com/jingxuan/search/<keyword>?type=general
```

> 注意：旧路径 `/search/<keyword>?type=general` 也可能出现，代码不应硬编码具体路径形式。

**网络请求 — 综合搜索（第一页）**（CDP 被动捕获）：

| 字段 | 值 |
|---|---|
| Method | GET |
| Path | `/aweme/v1/web/general/search/stream/` |
| 关键 query | `keyword`, `offset=0`, `count=10`, `search_channel=aweme_general`, `search_source=normal_search`, `list_type=single`, `query_correct_type=1`, `is_filter_search=0` |
| 响应类型 | chunked-json-extracted（流式分块） |

**响应结构**（综合搜索，流式 JSON）：

```
顶层字段: status_code, data, qc, cursor, has_more, ad_info, extra, log_pb,
          guide_search_words, global_doodle_config, polling_time, ops,
          multi_columns_info, douyin_ai_search_info, result_status

分块结构: chunk[0].data, chunk[2].data

用户结果路径: chunk[0].data[0].user_list[0].user_info
  → user_info.uid, user_info.short_id, user_info.nickname

视频结果路径:
  - chunk[0].data[0].user_list[0].items[].aweme_id
  - chunk[2].data[].aweme_info.aweme_id

分页字段: $.cursor, $.has_more
```

**样本数据**（2026-06-25 采集，关键词"深圳卫健委"）：

```json
{
  "chunkCount": 3,
  "cursor": 10,
  "has_more": 1,
  "user_uid": "98086956383",
  "user_short_id": "909051024",
  "sample_aweme_ids": ["7652067815729450250", "7654514480117796130"]
}
```

### B.3 Step 3 — 切换到"视频"Tab

**操作**: 点击上方 Tab 栏中的"视频"文字。

**DOM — Tab 栏**：

搜索页 header 下方文本 tab 区，包含：`综合 / 视频 / 用户 / 直播`

| Tab | 可见文本（精确匹配） |
|---|---|
| 综合 | `综合` |
| 视频 | `视频` |
| 用户 | `用户` |
| 直播 | `直播` |

> **AI Agent 注意**: Tab 选择器不稳定，优先按可见文本匹配，避免依赖 class。

**切换后 URL**：

```
https://www.douyin.com/jingxuan/search/<keyword>?type=video
```

### B.4 Step 4 — 视频搜索结果（第一页）

**网络请求 — 视频搜索（第一页）**（CDP 被动捕获）：

| 字段 | 值 |
|---|---|
| Method | GET |
| Path | `/aweme/v1/web/search/item/` |
| 关键 query | `keyword`, `offset=0`, `count=16`, `search_channel=aweme_video_web`, `search_source=switch_tab`, `list_type=single` |

**响应结构**（视频搜索）：

```
顶层字段: status_code, data, has_more, cursor, extra, log_pb, backtrace,
          global_doodle_config, path, mock_recall_path

结果数组路径: $.data
aweme_id 路径: $.data[].aweme_info.aweme_id
分页字段: $.has_more, $.cursor
```

**样本数据**：

```json
{
  "has_more": 1,
  "cursor": 16,
  "result_count": 16,
  "first_aweme_id": "7654514480117796130"
}
```

### B.5 Step 5 — 滚动加载第二页

**操作**: 在视频结果区域向下滚动。

**网络请求 — 视频搜索（第二页）**（CDP 被动捕获）：

| 字段 | 值 |
|---|---|
| Method | GET |
| Path | `/aweme/v1/web/search/item/` |
| 关键 query | `offset=16`, `count=10`, `search_id`（来自上一页响应）, `search_channel=aweme_video_web` |

**分页变化**：

```json
{
  "page1_offset": "0", "page1_cursor": 16,
  "page2_offset": "16", "page2_count": "10", "page2_cursor": 26
}
```

**第二页响应样本**：

```json
{
  "has_more": 1,
  "cursor": 26,
  "result_count": 10,
  "first_aweme_id": "7654786443654581546",
  "dedupe_against_page1": true
}
```

> 第二页与第一页 aweme_id 交集为空（去重正确）。

### B.6 Step 6 — 从 DOM 提取视频 ID（回退方案）

**DOM — 视频结果卡片链接**：

```html
<a href="https://www.douyin.com/video/7657110996686867722" ...>
```

**选择器**: `a[href*="/video/"]`

> ⚠️ **重要警告**: 页面可能保留上一个 `jingxuan` feed 的过期 `[data-aweme-id]` 节点。**不要**做全页 `[data-aweme-id]` 扫描，除非限定在可见搜索结果容器内。CDP 响应提取是主要数据源，DOM 仅作回退。

### B.7 Step 7 — 点击视频结果

**点击前 aweme_id**: `7654514480117796130`
**点击元素**: `a[href*="/video/7654514480117796130"]`

**点击后 URL**（搜索页 modal 模式）：

```
https://www.douyin.com/search/<keyword>?modal_id=7654514480117796130&type=video
```

> 注意：点击后不是跳转到 `/video/<id>`，而是搜索页内 modal。URL 中 ID 位置为 `modal_id=`。

### B.8 Step 8 — 转入流程 C 采集评论

将搜索得到的 `aweme_id` 列表传入 direct-url 评论采集流程（见第 5 节）。

---

## 4. 搜索请求参数汇总表

| 流程 | Endpoint | 关键 params |
|---|---|---|
| 综合 tab | `/aweme/v1/web/general/search/stream/` | `keyword`, `offset=0`, `count=10`, `search_channel=aweme_general`, `search_source=normal_search`, `list_type=single` |
| 视频 tab 第 1 页 | `/aweme/v1/web/search/item/` | `keyword`, `offset=0`, `count=16`, `search_channel=aweme_video_web`, `search_source=switch_tab`, `list_type=single` |
| 视频 tab 第 2 页 | `/aweme/v1/web/search/item/` | `offset=16`, `count=10`, `search_id`, `search_channel=aweme_video_web` |

> 分页: `cursor` / `has_more` 在响应中返回。`has_more=1` 时继续滚动。

---

## 5. 流程 C — 直达视频评论采集

### C.0 ID 归一化

支持以下输入格式，统一解析为 `aweme_id`：

| 格式 | 示例 |
|---|---|
| 纯数字 ID | `7657110996686867722` |
| 视频 URL | `https://www.douyin.com/video/<aweme_id>` |
| modal_id | `?modal_id=<aweme_id>` |
| aweme_id param | `?aweme_id=<aweme_id>` |
| item_id param | `?item_id=<aweme_id>` |

### C.1 Step 1 — 导航到视频页

```
https://www.douyin.com/video/<aweme_id>
```

> ⚠️ **已知 Bug (P0)**: direct URL 路径在导航后才启动 CDP collector，但页面可能在导航期间预加载/打开评论。需要 arm collector 之前导航，或 arm 后强制重新打开评论面板。

### C.2 Step 2 — 启动/重置 CDP collector

**操作**: 在任何评论触发动作之前，启动或重置 CDP response collector。

> **AI Agent 注意**: 确保 collector 在评论面板打开之前就已 armed，否则会丢失已加载的评论响应。

### C.3 Step 3 — 确认当前页面是目标视频

检查 URL 中的 `aweme_id` 与目标一致。

### C.4 Step 4 — 打开/验证评论面板

**操作**: 点击评论图标打开评论面板。

**DOM — 评论图标**：

```html
<div class="KqyADpcN tvnVKTp7 Qdw5P5DX" data-e2e="feed-comment-icon">
  <div class="jp8u3iov">
    <div><svg>...</svg></div>  <!-- 评论气泡图标 -->
  </div>
  <div class="X_wB9MpJ RfKJW3Qx">2.0万</div>  <!-- 评论数 -->
</div>
```

**关键选择器**:

| 元素 | 选择器 |
|---|---|
| 评论图标（点击打开面板） | `[data-e2e="feed-comment-icon"]` |
| 评论面板容器 | `[data-e2e="comment-list"]` |
| 单条评论项 | `[data-e2e="comment-item"]` |

**DOM — 评论面板结构**：

```html
<div data-e2e="comment-list" class="Rwb9ssMc comment-mainContent ufktjxUm">
  <div>
    <div class="UuCzPLbi" data-e2e="comment-item">
      <div class="ElTDPJYl comment-item-avatar">
        <div class="obhJm_Xz" data-click-from="click_icon">...</div>
      </div>
      <!-- 评论内容、点赞、回复按钮等 -->
    </div>
    <!-- 更多 comment-item -->
  </div>
</div>
```

> **评论层级说明**: 评论区有两级评论。直接展示、不附属于其他评论的称为**一级评论**。有回复的一级评论称为**母评论**，其下挂的回复称为**二级评论**。需要采集所有一二级评论。

### C.5 Step 5 — 被动采集评论 CDP 响应

**只 drain 相关的 CDP 响应**：

| Endpoint | 用途 | 关键 query |
|---|---|---|
| `/aweme/v1/web/comment/list/` | 一级评论列表 | `aweme_id=<current>`, `cursor`, `count=10`, `item_type=0` |
| `/aweme/v1/web/comment/list/reply/` | 二级评论（回复）列表 | `item_id=<current>`, `cursor`, `count` |

**评论列表请求示例**（脱敏）：

```
GET https://www-hj.douyin.com/aweme/v1/web/comment/list/
  ?device_platform=webapp
  &aid=6383
  &channel=channel_pc_web
  &aweme_id=7128272220413054221
  &cursor=0
  &count=10
  &item_type=0
  &insert_ids=
  &whale_cut_token=
  &cut_version=1
  &rcFT=
  &update_version_code=170400
  ...
  &msToken=<redacted>
  &a_bogus=<redacted>
  &verifyFp=<redacted>
  &fp=<redacted>
```

> Host 可能是 `www.douyin.com` 或 `www-hj.douyin.com`，代码应按 path 匹配而非 host。

### C.6 Step 6 — 滚动评论面板加载更多

**操作**: 在评论面板容器内滚动，而非整页滚动。

**滚动目标**: `[data-e2e="comment-list"]`

**翻页机制**: `cursor` 取上一页响应值，直到 `has_more=0`。

### C.7 Step 7 — 展开二级评论（母评论回复）

**逐个处理可见的母评论**，遇到"展开 N 条回复"按钮时点击展开。

#### Step 7.1 — 遇到"展开 N 条回复"按钮

**DOM — 展开回复按钮**：

```html
<button type="button" class="J_mtqkIZ comment-reply-expand-btn">
  <div class="RwyysWNh"></div>
  <div class="f8nOLNQF">
    <span>展开15条回复</span>
    <span role="img" class="semi-icon semi-icon-default">
      <svg class="WxX_Ta2m">...</svg>  <!-- 向下箭头 -->
    </span>
  </div>
</button>
```

**匹配**: 按钮文本匹配正则 `^展开\d+条回复$`

#### Step 7.2 — 点击展开后，判断状态

| 出现的按钮 | 文本 | 操作 |
|---|---|---|
| 展开更多（第 1 种样式） | `展开更多` | 继续点击（Step 7.3） |
| 展开更多（第 2 种样式） | `展开更多` | 继续点击（Step 7.3） |
| 收起 | `收起` | 该母评论完成，跳到下一个一级评论（Step 7.4） |

**DOM — "展开更多"按钮（样式 1）**：

```html
<button type="button" class="FgYRerj2">
  <div class="BeJYh9vc"></div>
  <div class="xYPAOE0i">
    <span>展开更多</span>
    <span role="img" class="semi-icon semi-icon-default">
      <svg class="XGIT8Ijt">...</svg>
    </span>
  </div>
</button>
```

**DOM — "展开更多"按钮（样式 2）**：

```html
<button type="button" class="AlC_XilC">
  <div class="kdnBmKza"></div>
  <div class="bgz8RRCZ">
    <span>展开更多</span>
    <span role="img" class="semi-icon semi-icon-default">
      <svg class="Be4xwHMw">...</svg>
    </span>
  </div>
</button>
```

> **AI Agent 注意**: 两种"展开更多"按钮 class 不同，应同时匹配两种选择器或按文本 `展开更多` 匹配。

#### Step 7.3 — 点击"展开更多"

点击后等待回复列表加载完成（CDP 响应到达 + DOM 更新）。继续检查是否还有"展开更多"，重复直到出现"收起"。

#### Step 7.4 — 跳到下一个一级评论

当出现"收起"按钮时，该母评论的回复已全部加载，移动到下一个一级评论。

### C.8 Step 8 — 展开失败处理

**DOM — 失败 Toast**：

```html
<div class="eBcBNgnP NfyOpHiT" data-e2e="toast">展开回复失败</div>
```

**选择器**: `[data-e2e="toast"]`，文本包含 `展开回复失败`

**处理逻辑**:

1. 遇到"展开回复失败" toast → 重试该母评论展开操作。
2. 最多重试 **3 次**。
3. 3 次仍失败 → 记录该母评论 ID 为失败，跳到下一个一级评论继续采集。
4. 不要因单个母评论失败而中断整个视频采集。

### C.9 Step 9 — 标记视频完成状态

| 条件 | 状态 |
|---|---|
| 持久化评论数满足预期数量规则 | `COMMENTS_COMPLETE` |
| UI/API 显示有评论但保存 0 条 | `COMMENTS_PARTIAL` |
| 无评论 | `COMMENTS_EMPTY`（或按业务逻辑） |

> **关键**: 只有当持久化评论数满足预期计数规则时才标记完成。如果 UI/API 显示有评论但保存 0 条，保留 `COMMENTS_PARTIAL`。

---

## 6. 流程 A — 进入作品浏览模式后

> 从用户主页点击第一个视频后（A.4），会进入 feed 模式。以下步骤与流程 C 重叠。

### 6.1 Step 1 — 点击"我知道了"按钮

**DOM — "我知道了"按钮**（首次进入 feed 模式时出现）：

```html
<button class="semi-button semi-button-primary k_berzeZ"
        type="button" aria-disabled="false">
  <span class="semi-button-content" x-semi-prop="children">我知道了</span>
</button>
```

**选择器**: 按钮文本 `我知道了`（`span.semi-button-content`）

### 6.2 Step 2 — 点击评论图标

同 C.4，使用 `[data-e2e="feed-comment-icon"]`。

### 6.3 Step 3+ — 评论采集

同 C.5 ~ C.9。

---

## 7. 关键选择器速查表

| 用途 | 选择器 | 来源流程 |
|---|---|---|
| 搜索输入框 | `input[data-e2e="searchbar-input"]` | B |
| 搜索按钮 | `button[data-e2e="searchbar-button"]` | B |
| 清除搜索 | `[data-e2e="clear-search"]` | B |
| 搜索结果用户卡片 | `div.search-result-card a[href*="/user/"]` | B |
| 搜索结果视频链接 | `a[href*="/video/"]` | B |
| 视频卡片（用户主页） | `li.wqW3g_Kl a[href*="/video/"]` | A |
| 到底标志 | `div.E5QmyeTo`（文本 `暂时没有更多了`） | A |
| "我知道了"按钮 | `button.semi-button-primary span.semi-button-content`（文本 `我知道了`） | A→feed |
| 评论图标 | `[data-e2e="feed-comment-icon"]` | C |
| 评论面板 | `[data-e2e="comment-list"]` | C |
| 评论项 | `[data-e2e="comment-item"]` | C |
| 展开回复按钮 | `button.comment-reply-expand-btn`（文本 `展开N条回复`） | C |
| 展开更多按钮 | 按文本 `展开更多` 匹配（两种 class） | C |
| 收起按钮 | 按文本 `收起` 匹配 | C |
| 失败 Toast | `[data-e2e="toast"]`（文本 `展开回复失败`） | C |
| 登录弹窗 | `#login-panel-new` | A/B/C |

---

## 8. 关键网络请求 Endpoint 速查表

| 用途 | Path | 关键 params | 响应 ID 路径 |
|---|---|---|---|
| 用户信息 | `/aweme/v1/web/user/profile/other/` | `sec_user_id` | `user.uid` |
| 用户作品列表 | `/aweme/v1/web/aweme/post/` | `sec_user_id`, `max_cursor`, `count=18` | `aweme_list[].aweme_id` |
| 综合搜索 | `/aweme/v1/web/general/search/stream/` | `keyword`, `offset`, `count=10`, `search_channel=aweme_general` | `chunk[2].data[].aweme_info.aweme_id` |
| 视频搜索 | `/aweme/v1/web/search/item/` | `keyword`, `offset`, `count=16`, `search_channel=aweme_video_web` | `data[].aweme_info.aweme_id` |
| 一级评论列表 | `/aweme/v1/web/comment/list/` | `aweme_id`, `cursor`, `count=10`, `item_type=0` | `comments[].cid` |
| 二级评论列表 | `/aweme/v1/web/comment/list/reply/` | `item_id`, `cursor`, `count` | `comments[].cid` |

> Host 可能是 `www.douyin.com` 或 `www-hj.douyin.com`，按 path 匹配。
> 签名参数（`msToken`, `a_bogus`, `verifyFp`, `fp`, `uifid`）由浏览器自动生成，**不要**在 Rust 中构造。

---

## 9. 风控 / 验证码处理

风控状态必须作为**一等阻塞状态**处理，不能当作正常空数据。

### 9.1 检测条件

**URL 路径包含**（任一即判定为风控）：

```
/verify
/captcha
/passport/check
/passport/verify
/sec_verify
```

**DOM 检测**: 可见的验证码/滑块容器（class 匹配 captcha/slider 模式）。

**登录墙**: 页面显示"登录后即可搜索更多精彩视频"。

### 9.2 处理策略

| 模式 | 行为 |
|---|---|
| Headed | 等待人工清除（设置显式超时），清除后继续 |
| Headless | fail fast，提示用户用 headed 模式预热 profile 或使用 `--restrict-to-post-ids` |

> **禁止**: 风控可见时继续滚动或点击。

---

## 10. Profile 锁冲突

### 10.1 问题

一个持久化 `browser_profile` 只能被一个 Chrome 进程使用。如果 DevTools 或另一个 scraper 实例持有 `SingletonLock`，Chaser 会在导航前 abort。

### 10.2 解决

- 关闭占用 profile 的浏览器进程。
- 或使用独立 profile 目录。
- 建议在启动 Chrome 前预检 `browser_profile/SingletonLock` 是否存在。

---

## 11. 已知 Bug（待修复）

### P0-1. 关键词 DOM 回退可能包含过期非搜索视频

- **证据**: `/jingxuan/search/<keyword>?type=video` 页面同时有当前结果 `a[href*="/video/"]` 和大量过期的全页 `[data-aweme-id]` 值。
- **代码位置**: `src/scraper/douyin/by_author_id.rs::collect_aweme_ids_from_search_dom`
- **修复计划**: 限定 DOM 回退到可见搜索结果卡片/锚点；移除或大幅收窄原始 `[data-aweme-id]` 采集；保留 CDP 响应提取为主要数据源。

### P0-2. 直达视频可能丢失已加载评论

- **证据**: live run 看到面板打开有 5 条评论项，`ui=9`，但 CDP 保存 0 条，标记 partial。
- **原因**: direct URL 路径在导航后才启动 CDP collector，页面可能在 collector armed 之前预加载/打开评论。
- **代码位置**: `collect_comments_via_direct_urls`, `start_cdp_response_collector`, `run_collection_loop`, `process_comment_responses_cdp`
- **修复计划**: 在评论触发导航前 arm collector，或 arm 后强制重新打开评论面板；增加 accepted comment-list 响应计数和当前 DOM 项数日志。

### P1-1. UI 评论数解析可能取错数字

- **证据**: live run 日志 `ui=9`，但搜索卡片显示不同可见数；面板有 5 个初始 DOM 项。
- **代码位置**: `src/scraper/douyin/utils.rs::read_ui_comment_count`
- **修复计划**: 优先取活动视频 action bar 的评论数；避免扫描可能读到通知/点赞/过期数的 side-action。

### P1-2. Profile 锁失败未作为可操作状态上报

- **证据**: 首次 live run 在 `browser_profile/SingletonLock` 失败。
- **修复计划**: 启动 Chrome 前预检 profile 锁路径。

---

## 12. 证据文件清单

以下证据文件保存于 `plan/evidence/douyin-search/`：

```
general-page1-request.json
general-page1-response-sample.json
video-page1-request.json
video-page1-response-sample.json
video-page2-request.json
video-page2-response-sample.json
dom-selectors.json
```

---

## 13. 验证命令

```bash
# 构建
cargo build

# 运行搜索 URL allowlist 测试
cargo test search_response_url_allowlist_covers_current_search_endpoints

# 存储 tests
cargo test storage::tests

# 全部 tests
cargo test

# 直达视频 live run 示例
cargo run -- \
  --config /tmp/dy_workflow_probe_config.toml \
  --platform douyin \
  --task by-author-id \
  --sec-user-id MS4wLjABAAAAh7MdVA-UbMYLeO3_zhA_Z-Mrkh8cDwBCU_qQqucnrFE \
  --restrict-to-post-ids https://www.douyin.com/video/7657110996686867722
```

---

## 14. 2026-06-30 Live Run 证据

- `https://www.douyin.com/jingxuan` 在已登录 DevTools session 中无 captcha 加载。
- 搜索选择器稳定：`input[data-e2e="searchbar-input"]` + `button[data-e2e="searchbar-button"]`。
- 搜索导航使用 `/jingxuan/search/<keyword>`。
- 视频 tab 通过可见文本 `视频` 选择。
- 搜索结果 DOM 暴露当前结果链接 `https://www.douyin.com/video/7657110996686867722`。
- 同一页含过期 `[data-aweme-id]` 值，确认全页 DOM 回退污染风险。
- Direct-video run: 项目 `browser_profile` 因 `SingletonLock` 失败 → 换 `/tmp/dy_workflow_probe_profile` 成功。
- 无初始 captcha。
- 页面报告 `ui=9` 和 `open_with_items (comment_items=5)`。
- 保存 `0` 条评论，标记 `COMMENTS_PARTIAL`。
- DB 检查：`douyin_douyinvideoraw.status=COMMENTS_PARTIAL`，`count(douyin_douyincommentraw)=0`。
