# 抖音 Web 爬虫参考资料（给 AI 辅助编程用）

> **用途说明**：本文件整理自 `Douyin_TikTok_Download_API` 项目（Python），作为 Rust 新项目的参考资料。
>
> **本项目采用浏览器 CDP 监听路线**，签名（`a_bogus` / `X-Bogus`）由浏览器内抖音 JS 自动生成，**不要参考签名算法文件**。
>
> 本资料用于：① CDP 监听时匹配 URL；② 定义 Rust 数据结构；③ 配置请求头；④ 解析短链；⑤ 错误分类设计。

---

## 一、API 接口地址表（CDP 监听 URL 匹配用）

来源：`crawlers/douyin/web/endpoints.py`

**用途**：CDP `Network.responseReceived` 触发时，用 `url.contains(...)` 判断响应属于哪类数据。

```python
class DouyinAPIEndpoints:
    # ===== 域名 =====
    DOUYIN_DOMAIN      = "https://www.douyin.com"
    IESDOUYIN_DOMAIN   = "https://www.iesdouyin.com"
    LIVE_DOMAIN        = "https://live.douyin.com"
    LIVE_DOMAIN2       = "https://webcast.amemv.com"
    SSO_DOMAIN         = "https://sso.douyin.com"
    WEBCAST_WSS_DOMAIN = "wss://webcast5-ws-web-lf.douyin.com"

    # ===== 作品相关 =====
    TAB_FEED        = f"{DOUYIN_DOMAIN}/aweme/v1/web/tab/feed/"              # 首页Feed
    BASE_AWEME      = f"{DOUYIN_DOMAIN}/aweme/v1/web/aweme/"                  # 作品基本
    POST_DETAIL     = f"{DOUYIN_DOMAIN}/aweme/v1/web/aweme/detail/"          # 作品详情
    POST_RELATED    = f"{DOUYIN_DOMAIN}/aweme/v1/web/aweme/related/"         # 相关推荐
    POST_DANMAKU    = f"{DOUYIN_DOMAIN}/aweme/v1/web/danmaku/get_v2/"        # 弹幕
    LOCATE_POST     = f"{DOUYIN_DOMAIN}/aweme/v1/web/locate/post/"           # 定位作品

    # ===== 用户相关 =====
    USER_SHORT_INFO = f"{DOUYIN_DOMAIN}/aweme/v1/web/im/user/info/"          # 用户短信息
    USER_DETAIL     = f"{DOUYIN_DOMAIN}/aweme/v1/web/user/profile/other/"    # 用户详情
    USER_POST       = f"{DOUYIN_DOMAIN}/aweme/v1/web/aweme/post/"            # 用户作品
    USER_FAVORITE_A = f"{DOUYIN_DOMAIN}/aweme/v1/web/aweme/favorite/"        # 用户喜欢A
    USER_FAVORITE_B = f"{IESDOUYIN_DOMAIN}/web/api/v2/aweme/like/"           # 用户喜欢B
    USER_FOLLOWING  = f"{DOUYIN_DOMAIN}/aweme/v1/web/user/following/list/"   # 关注列表
    USER_FOLLOWER   = f"{DOUYIN_DOMAIN}/aweme/v1/web/user/follower/list/"    # 粉丝列表
    USER_HISTORY    = f"{DOUYIN_DOMAIN}/aweme/v1/web/history/read/"          # 历史记录
    USER_COLLECTION = f"{DOUYIN_DOMAIN}/aweme/v1/web/aweme/listcollection/"  # 收藏
    USER_COLLECTS   = f"{DOUYIN_DOMAIN}/aweme/v1/web/collects/list/"         # 收藏夹
    USER_COLLECTS_VIDEO   = f"{DOUYIN_DOMAIN}/aweme/v1/web/collects/video/list/"   # 收藏夹作品
    USER_MUSIC_COLLECTION = f"{DOUYIN_DOMAIN}/aweme/v1/web/music/listcollection/"  # 音乐收藏

    # ===== Feed 流 =====
    FRIEND_FEED     = f"{DOUYIN_DOMAIN}/aweme/v1/web/familiar/feed/"         # 朋友作品
    FOLLOW_FEED     = f"{DOUYIN_DOMAIN}/aweme/v1/web/follow/feed/"           # 关注作品
    DOUYIN_VIDEO_CHANNEL = f"{DOUYIN_DOMAIN}/aweme/v1/web/channel/feed/"     # 视频频道

    # ===== 合集 =====
    MIX_AWEME       = f"{DOUYIN_DOMAIN}/aweme/v1/web/mix/aweme/"             # 合集作品

    # ===== 搜索 =====
    GENERAL_SEARCH  = f"{DOUYIN_DOMAIN}/aweme/v1/web/general/search/single/" # 综合搜索
    VIDEO_SEARCH    = f"{DOUYIN_DOMAIN}/aweme/v1/web/search/item/"           # 视频搜索
    USER_SEARCH     = f"{DOUYIN_DOMAIN}/aweme/v1/web/discover/search/"       # 用户搜索
    LIVE_SEARCH     = f"{DOUYIN_DOMAIN}/aweme/v1/web/live/search/"           # 直播搜索
    SUGGEST_WORDS   = f"{DOUYIN_DOMAIN}/aweme/v1/web/api/suggest_words/"     # 推荐搜索词

    # ===== 评论 =====
    POST_COMMENT        = f"{DOUYIN_DOMAIN}/aweme/v1/web/comment/list/"          # 评论列表
    POST_COMMENT_REPLY  = f"{DOUYIN_DOMAIN}/aweme/v1/web/comment/list/reply/"    # 评论回复
    POST_COMMENT_PUBLISH = f"{DOUYIN_DOMAIN}/aweme/v1/web/comment/publish"       # 发表评论
    POST_COMMENT_DELETE  = f"{DOUYIN_DOMAIN}/aweme/v1/web/comment/delete/"       # 删除评论
    POST_COMMENT_DIGG    = f"{DOUYIN_DOMAIN}/aweme/v1/web/comment/digg"          # 点赞评论

    # ===== 直播 =====
    FOLLOW_USER_LIVE    = f"{DOUYIN_DOMAIN}/webcast/web/feed/follow/"            # 关注用户直播
    LIVE_INFO           = f"{LIVE_DOMAIN}/webcast/room/web/enter/"               # 直播信息
    LIVE_INFO_ROOM_ID   = f"{LIVE_DOMAIN2}/webcast/room/reflow/info/"           # 直播信息2
    LIVE_GIFT_RANK      = f"{LIVE_DOMAIN}/webcast/ranklist/audience/"            # 送礼排行
    LIVE_USER_INFO      = f"{LIVE_DOMAIN}/webcast/user/me/"                      # 直播用户信息

    # ===== 热榜 =====
    DOUYIN_HOT_SEARCH   = f"{DOUYIN_DOMAIN}/aweme/v1/web/hot/search/list/"      # 抖音热榜

    # ===== SSO 登录 =====
    SSO_LOGIN_GET_QR     = f"{SSO_DOMAIN}/get_qrcode/"                          # 获取二维码
    SSO_LOGIN_CHECK_QR   = f"{SSO_DOMAIN}/check_qrconnect/"                     # 检查扫码
    SSO_LOGIN_CHECK_LOGIN = f"{SSO_DOMAIN}/check_login/"                        # 检查登录
    SSO_LOGIN_REDIRECT   = f"{DOUYIN_DOMAIN}/login/"                            # 登录重定向
    SSO_LOGIN_CALLBACK   = f"{DOUYIN_DOMAIN}/passport/sso/login/callback/"      # 登录回调
```

---

## 二、请求参数模型（Rust struct 蓝本）

来源：`crawlers/douyin/web/models.py`

**用途**：① 混合模式下用 `reqwest` 调接口时序列化成 query string；② 知道每个接口需要哪些参数。

### 2.1 通用基础参数（所有接口都带）

```python
class BaseRequestModel(BaseModel):
    device_platform: str = "webapp"
    aid: str = "6383"
    channel: str = "channel_pc_web"
    pc_client_type: int = 1
    version_code: str = "290100"
    version_name: str = "29.1.0"
    cookie_enabled: str = "true"
    screen_width: int = 1920
    screen_height: int = 1080
    browser_language: str = "zh-CN"
    browser_platform: str = "Win32"
    browser_name: str = "Chrome"
    browser_version: str = "130.0.0.0"
    browser_online: str = "true"
    engine_name: str = "Blink"
    engine_version: str = "130.0.0.0"
    os_name: str = "Windows"
    os_version: str = "10"
    cpu_core_num: int = 12
    device_memory: int = 8
    platform: str = "PC"
    downlink: str = "10"
    effective_type: str = "4g"
    from_user_page: str = "1"
    locate_query: str = "false"
    need_time_list: str = "1"
    pc_libra_divert: str = "Windows"
    publish_video_strategy_type: str = "2"
    round_trip_time: str = "0"
    show_live_replay_strategy: str = "1"
    time_list_query: str = "0"
    whale_cut_token: str = ""
    update_version_code: str = "170400"
    msToken: str = ""  # 浏览器路线下由JS自动填充
```

### 2.2 各接口特有参数

```python
# 用户主页作品（翻页）
class UserPost(BaseRequestModel):
    max_cursor: int        # 翻页游标
    count: int             # 每页数量
    sec_user_id: str       # 用户安全ID

# 单个作品详情
class PostDetail(BaseRequestModel):
    aweme_id: str          # 作品ID

# 用户喜欢
class UserLike(BaseRequestModel):
    max_cursor: int
    count: int
    sec_user_id: str

# 用户收藏（POST）
class UserCollection(BaseRequestModel):
    cursor: int
    count: int

# 收藏夹作品（GET）
class UserCollectsVideo(BaseRequestModel):
    cursor: int
    count: int
    collects_id: str

# 合集作品
class UserMix(BaseRequestModel):
    cursor: int
    count: int
    mix_id: str

# 作品弹幕
class PostDanmaku(BaseRequestModel):
    item_id: str
    duration: int
    end_time: int
    start_time: int = 0

# 相关推荐
class PostRelated(BaseRequestModel):
    aweme_id: str
    count: int = 20
    filterGids: str              # "id,id,id"
    awemePcRecRawData: dict = {}
    sub_channel_id: int = 3

# 作品评论
class PostComments(BaseRequestModel):
    aweme_id: str
    cursor: int = 0
    count: int = 20
    item_type: int = 0
    insert_ids: str = ""
    whale_cut_token: str = ""
    cut_version: int = 1
    rcFT: str = ""

# 评论回复
class PostCommentsReply(BaseRequestModel):
    item_id: str
    comment_id: str
    cursor: int = 0
    count: int = 20
    item_type: int = 0

# 关注列表
class UserFollowing(BaseRequestModel):
    user_id: str = ""
    sec_user_id: str = ""
    offset: int = 0
    min_time: int = 0
    max_time: int = 0
    count: int = 20
    # source_type: 1=最近关注(需max_time) 3=最早关注(需min_time) 4=综合排序
    source_type: int = 4
    gps_access: int = 0
    address_book_access: int = 0
    is_top: int = 1

# 粉丝列表
class UserFollower(BaseRequestModel):
    user_id: str
    sec_user_id: str
    offset: int = 0
    min_time: int = 0
    max_time: int = 0
    count: int = 20
    # source_type: 1=最近关注(需max_time) 2=综合关注
    source_type: int = 1
    gps_access: int = 0
    address_book_access: int = 0
    is_top: int = 1

# 朋友Feed
class FriendFeed(BaseRequestModel):
    cursor: int = 0
    level: int = 1
    aweme_ids: str = ""
    room_ids: str = ""
    pull_type: int = 0
    address_book_access: int = 2
    gps_access: int = 2
    recent_gids: str = ""

# 关注Feed
class FollowFeed(BaseRequestModel):
    cursor: int = 0
    level: int = 1
    count: int = 20
    pull_type: str = ""

# 首页Feed
class PostFeed(BaseRequestModel):
    count: int = 10
    tag_id: str = ""
    share_aweme_id: str = ""
    live_insert_type: str = ""
    refresh_index: int = 1
    video_type_select: int = 1
    aweme_pc_rec_raw_data: dict = {}
    globalwid: str = ""
    pull_type: str = ""
    min_window: str = ""
    free_right: str = ""
    ug_source: str = ""
    creative_id: str = ""

# 定位作品（跳转到某作品位置）
class PostLocate(BaseRequestModel):
    sec_user_id: str
    max_cursor: str
    locate_item_id: str = ""
    locate_item_cursor: str
    locate_query: str = "true"
    count: int = 10
    publish_video_strategy_type: int = 2

# 直播信息
class UserLive(BaseLiveModel):
    web_rid: str
    room_id_str: str

# 直播送礼排行榜
class LiveRoomRanking(BaseRequestModel):
    webcast_sdk_version: int = 2450
    room_id: int
    rank_type: int = 30

# 推荐搜索词
class SuggestWord(BaseRequestModel):
    query: str = ""
    count: int = 8
    business_id: str
    from_group_id: str
    rsp_source: str = ""
    penetrate_params: dict = {}
```

### 2.3 直播基础模型

```python
class BaseLiveModel(BaseModel):
    aid: str = "6383"
    app_name: str = "douyin_web"
    live_id: int = 1
    device_platform: str = "web"
    language: str = "zh-CN"
    cookie_enabled: str = "true"
    screen_width: int = 1920
    screen_height: int = 1080
    browser_language: str = "zh-CN"
    browser_platform: str = "Win32"
    browser_name: str = "Edge"
    browser_version: str = "119.0.0.0"
    enter_source: Any = ""
    is_need_double_stream: str = "false"

class BaseLiveModel2(BaseModel):
    verifyFp: str = ""    # 由 VerifyFpManager 生成
    type_id: str = "0"
    live_id: str = "1"
    sec_user_id: str = ""
    version_code: str = "99.99.99"
    app_id: str = "1128"
    msToken: str = ""
```

---

## 三、请求头 / Cookie 配置模板

来源：`crawlers/douyin/web/config.yaml`

**用途**：① 混合模式 `reqwest` 请求头；② 浏览器实例请求头参考。**Cookie 需换成你自己的。**

```yaml
# ===== 抖音请求头 =====
TokenManager:
  douyin:
    headers:
      Accept-Language: "zh-CN,zh;q=0.8,zh-TW;q=0.7,zh-HK;q=0.5,en-US;q=0.3,en;q=0.2"
      # 注意：User-Agent 必须与浏览器实例一致，否则风控
      User-Agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/90.0.4430.212 Safari/537.36"
      Referer: "https://www.douyin.com/"
      # Cookie：唯一需要手动替换的部分，从浏览器 F12 复制
      Cookie: "<你的Cookie，包含 ttwid / s_v_web_id / passport_csrf_token 等>"

    proxies:
      http: ""
      https: ""

# ===== msToken 获取（混合模式备用）=====
    msToken:
      url: "https://mssdk.bytedance.com/web/report"
      magic: 538969122
      version: 1
      dataType: 8
      strData: "<长字符串，从浏览器抓>"
      User-Agent: "5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 ..."

# ===== ttwid 获取 =====
    ttwid:
      url: "https://ttwid.bytedance.com/ttwid/union/register/"
      data: '{"region":"cn","aid":1768,"needFid":false,"service":"www.ixigua.com","migrate_info":{"ticket":"","source":"node"},"cbUrlProtocol":"https","union":true}'
```

**关键 Cookie 字段说明**：

| 字段 | 作用 | 失效表现 |
|------|------|---------|
| `ttwid` | 设备标识，几乎所有接口必需 | 接口返回空 |
| `s_v_web_id` | 验证指纹 | 触发验证码 |
| `passport_csrf_token` | 登录态 CSRF | 登录接口 401 |
| `msToken` | 风控 token（120/128位） | 返回风控页 |
| `__ac_nonce` / `__ac_signature` | 反爬签名 | 返回空 |

---

## 四、短链解析逻辑（纯 HTTP，可直接移植 Rust）

来源：`crawlers/douyin/web/utils.py` 的 `SecUserIdFetcher` / `AwemeIdFetcher` / `WebCastIdFetcher`

**用途**：用户输入分享链接（`v.douyin.com/xxx`）时，302 重定向后正则提取 ID。浏览器路线下也用得上。

```python
class SecUserIdFetcher:
    """从用户主页链接提取 sec_user_id"""
    _DOUYIN_URL_PATTERN   = re.compile(r"user/([^/?]*)")
    _REDIRECT_URL_PATTERN = re.compile(r"sec_uid=([^&]*)")

    @classmethod
    async def get_sec_user_id(cls, url: str) -> str:
        url = extract_valid_urls(url)
        # 短链 v.douyin.com 走重定向后匹配 sec_uid=
        # 长链 www.douyin.com/user/xxx 直接匹配 user/xxx
        pattern = cls._REDIRECT_URL_PATTERN if "v.douyin.com" in url else cls._DOUYIN_URL_PATTERN
        # httpx 跟随重定向 follow_redirects=True
        async with httpx.AsyncClient(transport=transport, timeout=10) as client:
            response = await client.get(url, follow_redirects=True)
            match = pattern.search(str(response.url))
            return match.group(1)


class AwemeIdFetcher:
    """从作品链接提取 aweme_id"""
    _DOUYIN_VIDEO_URL_PATTERN     = re.compile(r"video/([^/?]*)")
    _DOUYIN_VIDEO_URL_PATTERN_NEW = re.compile(r"[?&]vid=(\d+)")
    _DOUYIN_NOTE_URL_PATTERN      = re.compile(r"note/([^/?]*)")
    _DOUYIN_DISCOVER_URL_PATTERN  = re.compile(r"modal_id=([0-9]+)")

    @classmethod
    async def get_aweme_id(cls, url: str) -> str:
        async with httpx.AsyncClient(timeout=10) as client:
            response = await client.get(url, follow_redirects=True)
            response_url = str(response.url)
            # 按顺序尝试 4 种 pattern
            for pattern in [
                cls._DOUYIN_VIDEO_URL_PATTERN,
                cls._DOUYIN_VIDEO_URL_PATTERN_NEW,
                cls._DOUYIN_NOTE_URL_PATTERN,
                cls._DOUYIN_DISCOVER_URL_PATTERN,
            ]:
                match = pattern.search(response_url)
                if match:
                    return match.group(1)
            raise APIResponseError("未找到 aweme_id")


class WebCastIdFetcher:
    """从直播链接提取 web_rid"""
    _DOUYIN_LIVE_URL_PATTERN = re.compile(r"live/([^/?]*)")
    # 示例: https://live.douyin.com/766545142636?room_id=...
```

**Rust 移植要点**：
- 用 `reqwest::Client::builder().redirect(reqwest::redirect::Policy::limited(10))`
- 正则用 `regex` crate
- 短链会 302 到完整 URL，重定向后的最终 URL 用 `response.url()` 获取

---

## 五、verifyFp / s_v_web_id 生成（纯算法，可移植）

来源：`crawlers/douyin/web/utils.py` 的 `VerifyFpManager`

**用途**：生成设备验证指纹，部分接口和登录流程需要。纯字符串操作，无依赖。

```python
class VerifyFpManager:
    @classmethod
    def gen_verify_fp(cls) -> str:
        """生成 verifyFp 与 s_v_web_id"""
        base_str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"
        t = len(base_str)
        # 当前毫秒时间戳转 36 进制
        milliseconds = int(round(time.time() * 1000))
        base36 = ""
        while milliseconds > 0:
            remainder = milliseconds % 36
            if remainder < 10:
                base36 = str(remainder) + base36
            else:
                base36 = chr(ord("a") + remainder - 10) + base36
            milliseconds = int(milliseconds / 36)
        r = base36
        # 构造 UUID 风格字符串
        o = [""] * 36
        o[8] = o[13] = o[18] = o[23] = "_"
        o[14] = "4"
        for i in range(36):
            if not o[i]:
                n = 0 or int(random.random() * t)
                if i == 19:
                    n = 3 & n | 8
                o[i] = base_str[n]
        return "verify_" + r + "_" + "".join(o)

    @classmethod
    def gen_s_v_web_id(cls) -> str:
        return cls.gen_verify_fp()
```

---

## 六、错误分类设计（Rust thiserror 蓝本）

来源：`crawlers/utils/api_exceptions.py`

**用途**：让爬虫根据错误类型决定"重试 / 换 Cookie / 降级浏览器"。

```python
class APIError(Exception):
    """所有 API 异常的基类"""
    def __init__(self, status_code=None):
        self.status_code = status_code

class APIConnectionError(APIError):
    """连接问题（网络、代理）→ 检查网络后重试"""

class APIUnavailableError(APIError):
    """服务不可用（503/维护）→ 等待后重试"""

class APINotFoundError(APIError):
    """端点不存在（404）→ 接口路径变更，需人工更新"""

class APIResponseError(APIError):
    """响应不符预期（空 body / 非 JSON / 风控页）→ 降级浏览器或换 Cookie"""

class APIRateLimitError(APIError):
    """速率限制（429）→ 退避加长间隔"""

class APITimeoutError(APIError):
    """请求超时 → 重试或降速"""

class APIUnauthorizedError(APIError):
    """授权失败（401）→ Cookie 失效，需重新登录/提取"""

class APIRetryExhaustedError(APIError):
    """重试次数用尽 → 告警人工介入"""
```

**Rust 等价实现建议**：

```rust
use thiserror::Error;

#[derive(Error, Debug)]
pub enum ApiError {
    #[error("连接失败: {0}")]
    Connection(String),
    #[error("服务不可用: {0}")]
    Unavailable(String),
    #[error("端点不存在: {0}")]
    NotFound(String),
    #[error("响应异常: {0}")]
    Response(String),
    #[error("速率限制: {0}")]
    RateLimit(String),
    #[error("超时: {0}")]
    Timeout(String),
    #[error("未授权（Cookie失效）: {0}")]
    Unauthorized(String),
    #[error("重试耗尽: {0}")]
    RetryExhausted(String),
}
```

---

## 七、异步客户端架构设计（设计模式参考，非代码移植）

来源：`crawlers/base_crawler.py`

**用途**：抄设计模式，不抄代码。Rust 用 `tokio` + `reqwest` 实现等价结构。

```python
class BaseCrawler:
    def __init__(self, proxies, max_retries=3, max_connections=50,
                 timeout=10, max_tasks=50, crawler_headers={}):
        # 1. 并发限制：信号量控制同时进行的任务数
        self.semaphore = asyncio.Semaphore(max_tasks)
        # 2. 连接池限制
        self.limits = httpx.Limits(max_connections=max_connections)
        # 3. 分层重试：
        #    - 底层连接重试（httpx transport）
        self.atransport = httpx.AsyncHTTPTransport(retries=max_retries)
        #    - 业务层重试（手动循环 + 退避）
        self._max_retries = max_retries
        # 4. 超时
        self.timeout = httpx.Timeout(timeout)
        # 5. 异步客户端（复用连接）
        self.aclient = httpx.AsyncClient(
            headers=crawler_headers,
            proxies=proxies,
            timeout=self.timeout,
            limits=self.limits,
            transport=self.atransport,
        )

    async def get_fetch_data(self, url):
        """业务层重试：循环 max_retries 次，空响应/超时则退避后重试"""
        for attempt in range(self._max_retries):
            response = await self.aclient.get(url, follow_redirects=True)
            if not response.text.strip():
                await asyncio.sleep(self._timeout)  # 退避
                continue
            return response
        raise APIRetryExhaustedError("获取端点数据失败, 次数达到上限")

    def parse_json(self, response):
        """JSON 解析兜底：先试 .json()，失败用正则 {.*} 提取"""
        if response.status_code == 200:
            try:
                return response.json()
            except json.JSONDecodeError:
                match = re.search(r"\{.*\}", response.text)
                return json.loads(match.group())
```

**Rust 对应实现**：

| Python | Rust |
|--------|------|
| `asyncio.Semaphore` | `tokio::sync::Semaphore` |
| `httpx.Limits` | `reqwest::Client` 自带连接池 |
| `httpx.AsyncHTTPTransport(retries)` | `reqwest` 无内置，用 `backoff` crate |
| `httpx.Timeout` | `reqwest::ClientBuilder::timeout()` |
| `asyncio.sleep` | `tokio::time::sleep` |
| 业务层重试循环 | `backoff::ExponentialBackoff` + 闭包 |

---

## 八、给 AI 的使用约定

将本文件作为 context 提供给 AI 时，附上以下指令：

```
本文件是抖音 Web 爬虫的参考资料。本项目采用 Rust + 浏览器 CDP 监听路线。

请遵循以下原则：
1. 签名（a_bogus / X-Bogus）由浏览器内抖音 JS 自动生成，不要实现签名算法。
2. 数据获取优先走 CDP Network.responseReceived 监听，用第一节 URL 表做匹配。
3. 用户输入分享链接时，用第四节的短链解析逻辑提取 ID（纯 HTTP 即可）。
4. 数据结构参考第二节，转成 Rust serde struct。
5. 请求头参考第三节，Cookie 从浏览器实例导出。
6. 错误处理参考第六节，用 thiserror 实现错误分类。
7. 异步并发参考第七节设计模式，用 tokio + reqwest。
8. 浏览器实例必须持久化 user-data-dir + 反检测参数。
9. 导航优先用 page.goto(URL)，避免 DOM 点击。
10. 加健康检查：定时探测固定 aweme_id，返回空则告警。
```
