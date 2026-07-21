# 抖音卫生主题采集核验（2026-07-13）

## 关键词结果

| 关键词/运行 | API 观察唯一视频 | 最终在库 | 差额 | 说明 |
|---|---:|---:|---:|---|
| 用户先前运行（报告 206） | 206 | 206 | 0 | 依据 03:47:20–03:48:32 时间窗推定；旧数据无关键词/task_id，不能严格归因 |
| 卫生 | 291 | 291 | 0 | API `has_more=false`，任务报告完整 |
| 卫健委 | 335 | 335 | 0 | 266 条本次新增/标记，69 条与历史数据重合 |

关键词搜索接口没有可靠的“全站理论总数”。因此，本项目采用“本次 API 实际观察到的
唯一视频数”作为可验证期望值，并与最终数据库存在数核对。

## 常见卫健委账号链接

| 账号 | 搜索命中视频 | 主页作品数 | 粉丝数 | 链接 |
|---|---:|---:|---:|---|
| 深圳卫健委 | 45 | 227 | 3,052,363 | https://www.douyin.com/user/MS4wLjABAAAASmI51U6XWUHSTXGgp4v8PL2pbRdHP79QFxUycuTS1FI |
| 郑州卫健委 | 22 | 搜索响应未提供 | 284,013 | https://www.douyin.com/user/MS4wLjABAAAAN3mVuTaPSj4R0rB3VGWtw5LSWuAQap2RNxV960UZYlQ |
| 洛阳卫健委 | 5 | 搜索响应未提供 | 244,722 | https://www.douyin.com/user/MS4wLjABAAAAvyQQORZratos46a3XU2JueybQpskzQQ70HaA0zqDNBY |

深圳卫健委的 227 来自主页 `/user/profile/other/` 响应。为避免无必要地全量重复采集，
本次主页核验使用一个已知视频作为早停白名单，成功找到 1/1；若执行完整作者任务，
理论目标应以 227 为基准，再比较实际唯一入库视频数。

## 数据完整性

- `data.db`：`PRAGMA integrity_check = ok`。
- 用户先前 206 条：aweme_id 全部唯一、URL 无重复、无孤立作者外键。
- 本次运行均为 `ID_ONLY`，没有采集评论。
