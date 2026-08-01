// 流程 A：按用户主页采集（Phase 3）
// 步骤：arm CDP 收集器 → 导航用户主页 → 登录/风控守卫 → 被动捕获
// /user/profile/other/（作者信息）与 /aweme/post/（作品分页）→ 滚动翻页
// → has_more=0 或「暂时没有更多了」到底 → 落库 author + video_raw。
// 硬规则：先 arm 后导航（防止预加载响应丢失）；风控出现即停手等人工。

use std::collections::HashSet;
use std::time::Duration;

use anyhow::bail;
use chaser_oxide::{Browser, ChaserPage};
use serde_json::Value;

use crate::config::get_config;
use crate::scraper::douyin::cdp::{CollectedResponse, ResponseCollector};
use crate::scraper::douyin::storage::{AuthorProfile, DbHandles, now_timestamp};
use crate::scraper::douyin::{actions, comments, guard, pacing, params, report};
use crate::{logerr, logln};

/// 登录/风控人工处理的最长等待（headed 模式扫码）
const BLOCK_CLEAR_MAX_WAIT: Duration = Duration::from_secs(300);
/// 等人工扫码登录的最长等待
const LOGIN_MAX_WAIT: Duration = Duration::from_secs(300);
/// 等首个 profile / post 响应的超时
const FIRST_RESPONSE_WAIT: Duration = Duration::from_secs(30);
/// 每轮滚动后等新作品分页响应的超时
const SCROLL_RESPONSE_WAIT: Duration = Duration::from_secs(8);
/// 连续无新响应且无到底标志的容忍轮数（防呆滚死循环）
const MAX_IDLE_SCROLL_ROUNDS: u32 = 6;
/// 滚动轮数硬上限（安全阀）
const MAX_SCROLL_ROUNDS: u32 = 400;

/// 页面真正的滚动容器（MCP 实地核对 2026-07-07）：抖音用户页 window/body 不滚动，
/// 懒加载由 `.route-scroll-container`（overflowY:auto 的路由级容器，语义类名非哈希）触底触发。
/// 注：`[data-e2e="user-post-list"]` 存在但不可滚动（overflow:visible），不能用它。
const SCROLL_CONTAINER: &str = ".route-scroll-container";
/// 每轮滚到底的最大滚轮步数
const SCROLL_STEPS_PER_ROUND: u32 = 20;
/// 到底文案（按文本匹配，不信 class）
const NO_MORE_TEXT: &str = "暂时没有更多了";

pub async fn task_scrape_by_author_id(
    _browser: &Browser,
    chaser: &ChaserPage,
    author_id: &str,
    id_only: bool,
    restrict_to_post_ids: Option<Vec<String>>,
    task_id: Option<String>,
) -> anyhow::Result<()> {
    // 归一化输入（支持主页 URL / sec_uid= / 裸 ID）
    let Some(sec_user_id) = params::normalize_sec_user_id(author_id) else {
        bail!("Invalid douyin author id: '{author_id}'");
    };

    let config = get_config();
    let mut db = DbHandles::from_config(&config)?;
    if let Some(task_id) = task_id.as_deref() {
        db.start_run(task_id, "by_author_id", &sec_user_id, &now_timestamp())?;
    }

    // 作品 ID 白名单（可选）：归一化后用于过滤落库
    let restrict_set: Option<HashSet<String>> = match restrict_to_post_ids {
        Some(ids) => {
            let normalized: HashSet<String> = ids
                .iter()
                .filter_map(|id| params::normalize_aweme_id(id))
                .collect();
            if normalized.is_empty() {
                bail!("restrict_to_post_ids contains no valid douyin video IDs or URLs");
            }
            if normalized.len() < ids.len() {
                logerr!(
                    "Ignored {} invalid restrict_to_post_ids entries",
                    ids.len() - normalized.len()
                );
            }
            Some(normalized)
        }
        None => None,
    };

    // 先占位作者行，保证外键就绪
    db.ensure_author_exists(&sec_user_id, &now_timestamp())?;

    // ===== 硬规则：先 arm 后导航 =====
    let mut collector =
        ResponseCollector::arm(chaser, &[params::USER_PROFILE_PATH, params::USER_POST_PATH])
            .await?;

    let profile_url = params::user_profile_url(&sec_user_id);
    logln!("Navigating to user profile: {profile_url}");
    chaser.goto(&profile_url).await?;

    // 登录动作：未登录时抖音只回第一批作品且滚动触发登录墙，
    // 所以先等人工扫码（sessionid cookie 出现）再继续
    guard::ensure_logged_in(chaser, LOGIN_MAX_WAIT).await?;

    // 风控：headed 等人工处理（滑块等），超时报错
    guard::ensure_not_blocked(chaser, BLOCK_CLEAR_MAX_WAIT).await?;

    // ===== 作者信息（/user/profile/other/）=====
    let mut profile_aweme_count = None;
    match collector
        .wait_for_path(params::USER_PROFILE_PATH, FIRST_RESPONSE_WAIT)
        .await
    {
        Some(resp) => match parse_author_profile(&resp.body) {
            Some(profile) => {
                profile_aweme_count = profile.aweme_count;
                logln!(
                    "Captured author profile: nickname={:?}, aweme_count={:?}",
                    profile.nickname,
                    profile.aweme_count
                );
                db.save_author_profile(&sec_user_id, &profile, &now_timestamp())?;
            }
            None => {
                logerr!("Profile response captured but failed to parse user object");
            }
        },
        // profile 偶发缺失不致命：作品采集照常进行
        None => {
            logerr!("No /user/profile/other/ response within timeout; continuing");
        }
    }

    // ===== 作品列表：首页响应 + 滚动翻页 =====
    let mut saved_ids: HashSet<String> = HashSet::new();
    let mut has_more = true;
    let mut idle_rounds: u32 = 0;
    let mut post_pages: u32 = 0;
    let mut stop_reason = "not_started";

    // 首页作品响应（导航即触发，无需滚动）
    if let Some(resp) = collector
        .wait_for_path(params::USER_POST_PATH, FIRST_RESPONSE_WAIT)
        .await
    {
        post_pages += 1;
        has_more = process_post_response(
            &resp,
            &sec_user_id,
            id_only,
            restrict_set.as_ref(),
            task_id.as_deref(),
            &mut db,
            &mut saved_ids,
        )?;
        stop_reason = if has_more {
            "running"
        } else {
            "api_has_more_false"
        };
    } else {
        // 无首页响应可能是空账号或页面异常，继续走滚动兜底判断
        logerr!("No first /aweme/post/ response within timeout");
    }

    let mut round: u32 = 0;
    while has_more && round < MAX_SCROLL_ROUNDS {
        round += 1;

        // 每轮滚动前检查风控（硬规则：阻塞即停手）
        guard::ensure_not_blocked(chaser, BLOCK_CLEAR_MAX_WAIT).await?;

        // 滚到当前内容底部才会触发下一页请求（固定 delta 追不上内容增长，历史 bug）
        let reached_bottom =
            actions::scroll_container_to_bottom(chaser, SCROLL_CONTAINER, SCROLL_STEPS_PER_ROUND)
                .await?;
        if !reached_bottom {
            logln!(
                "Scroll round {round}: container did not reach bottom (overlay or selector issue?)"
            );
        }
        pacing::between_actions().await;

        // 收取本轮触发的作品分页响应（可能 0 条或多条）
        let mut got_new_response = false;
        if let Some(resp) = collector
            .wait_for_path(params::USER_POST_PATH, SCROLL_RESPONSE_WAIT)
            .await
        {
            got_new_response = true;
            post_pages += 1;
            has_more = process_post_response(
                &resp,
                &sec_user_id,
                id_only,
                restrict_set.as_ref(),
                task_id.as_deref(),
                &mut db,
                &mut saved_ids,
            )?;
            stop_reason = if has_more {
                "running"
            } else {
                "api_has_more_false"
            };
        }
        // 缓冲里可能还有同批次的额外分页响应，一并处理。
        // 响应按到达顺序处理，has_more 以最新一条为准（不做 AND，避免旧响应误停翻页）
        for resp in collector.drain() {
            if resp.matches(params::USER_POST_PATH) {
                got_new_response = true;
                post_pages += 1;
                has_more = process_post_response(
                    &resp,
                    &sec_user_id,
                    id_only,
                    restrict_set.as_ref(),
                    task_id.as_deref(),
                    &mut db,
                    &mut saved_ids,
                )?;
                stop_reason = if has_more {
                    "running"
                } else {
                    "api_has_more_false"
                };
            }
        }

        // 到底判定双保险：has_more=0（响应内）或到底文案（DOM）
        if actions::visible_text_exists(chaser, SCROLL_CONTAINER, NO_MORE_TEXT).await? {
            logln!("Reached end marker text: {NO_MORE_TEXT}");
            // DOM 到底与 API has_more=0 同样是完整结束证据，避免任务被误标 PARTIAL。
            stop_reason = if has_more {
                "dom_end_marker"
            } else {
                "api_has_more_false+dom_end_marker"
            };
            has_more = false;
            break;
        }

        // 白名单全部命中即可提前停止翻页（Phase 4：直达评论采集不需要全量列表）
        if let Some(allow) = restrict_set.as_ref() {
            if allow.iter().all(|id| saved_ids.contains(id)) {
                logln!("All restrict_to_post_ids found; stopping pagination early");
                stop_reason = "allowlist_complete";
                break;
            }
        }

        if got_new_response {
            idle_rounds = 0;
        } else {
            idle_rounds += 1;
            logln!(
                "Scroll round {round}: no new post response ({idle_rounds}/{MAX_IDLE_SCROLL_ROUNDS} idle)"
            );
            if idle_rounds >= MAX_IDLE_SCROLL_ROUNDS {
                logerr!(
                    "No new responses after {MAX_IDLE_SCROLL_ROUNDS} idle scroll rounds; stopping pagination"
                );
                stop_reason = "idle_round_limit";
                break;
            }
        }
    }

    if round >= MAX_SCROLL_ROUNDS && has_more {
        logerr!("Hit hard scroll-round limit ({MAX_SCROLL_ROUNDS}); pagination may be incomplete");
        stop_reason = "hard_round_limit";
    }

    logln!(
        "Flow A done for {sec_user_id}: {} videos saved (id_only={id_only})",
        saved_ids.len()
    );

    // 停掉流程 A 的收集器再进入流程 C（各自 arm 各自的 path）
    drop(collector);

    // ===== 流程 C：逐视频评论采集（Phase 4）=====
    // id_only 模式只采 ID，不进评论；白名单存在时只采白名单内的视频。
    if !id_only {
        let targets: Vec<String> = match restrict_set.as_ref() {
            Some(allow) => {
                let missing: Vec<_> = allow.difference(&saved_ids).cloned().collect();
                if !missing.is_empty() {
                    logerr!(
                        "Skipping {} whitelist videos not found for this author: {}",
                        missing.len(),
                        missing.join(",")
                    );
                }
                allow.intersection(&saved_ids).cloned().collect()
            }
            None => saved_ids.iter().cloned().collect(),
        };
        logln!("Starting comment collection for {} videos", targets.len());
        let mut empty_response_breaker = comments::EmptyResponseCircuitBreaker::default();
        for (i, aweme_id) in targets.iter().enumerate() {
            logln!(
                "[{}/{}] Collecting comments for video {aweme_id}",
                i + 1,
                targets.len()
            );
            let outcome = comments::task_collect_comments(chaser, &mut db, aweme_id).await?;
            logln!(
                "Video {aweme_id}: {} primary + {} reply comments, status={}, elapsed={:.1}s",
                outcome.primary_saved,
                outcome.reply_saved,
                outcome.status,
                outcome.elapsed_seconds
            );
            if let Err(error) = empty_response_breaker.observe(aweme_id, &outcome) {
                if let Some(task_id) = task_id.as_deref() {
                    let stats = db.video_run_stats(task_id)?;
                    db.finish_run(
                        task_id,
                        "FAILED",
                        saved_ids.len() as i64,
                        stats.total,
                        &now_timestamp(),
                    )?;
                    let path = report::write_run_report(
                        task_id,
                        "by_author_id",
                        &sec_user_id,
                        saved_ids.len(),
                        "FAILED",
                        &stats,
                        None,
                    )?;
                    logln!("Failed run report: {}", path.display());
                }
                return Err(error);
            }
            pacing::between_videos().await;
        }
    }

    if let Some(task_id) = task_id.as_deref() {
        let stats = db.video_run_stats(task_id)?;
        let pagination_complete = !has_more || stop_reason == "allowlist_complete";
        let run_status = report::completion_status(pagination_complete, !id_only, &stats);
        let profile_total =
            profile_aweme_count.map_or_else(|| "unknown".to_string(), |value| value.to_string());
        let profile_gap = profile_aweme_count
            .map(|value| value - saved_ids.len() as i64)
            .map_or_else(|| "unknown".to_string(), |value| value.to_string());
        let details = format!(
            "## Author pagination evidence\n\n\
             | Metric | Value |\n|---|---:|\n\
             | Profile-reported works | {profile_total} |\n\
             | Unique videos observed this run | {} |\n\
             | Profile minus observed | {profile_gap} |\n\
             | Post API pages captured | {post_pages} |\n\
             | Outer scroll rounds | {round} |\n\
             | Stop reason | `{stop_reason}` |\n",
            saved_ids.len(),
        );
        db.finish_run(
            task_id,
            run_status,
            saved_ids.len() as i64,
            stats.total,
            &now_timestamp(),
        )?;
        let path = report::write_run_report(
            task_id,
            "by_author_id",
            &sec_user_id,
            saved_ids.len(),
            run_status,
            &stats,
            Some(&details),
        )?;
        logln!("Run report: {}", path.display());
    }

    Ok(())
}

/// 处理一条 /aweme/post/ 分页响应：落库 aweme_list，返回 has_more
fn process_post_response(
    resp: &CollectedResponse,
    sec_user_id: &str,
    id_only: bool,
    restrict_set: Option<&HashSet<String>>,
    task_id: Option<&str>,
    db: &mut DbHandles,
    saved_ids: &mut HashSet<String>,
) -> anyhow::Result<bool> {
    let (items, has_more) = parse_post_page(&resp.body)?;
    let now = now_timestamp();

    let mut new_count = 0usize;
    for item in &items {
        // 白名单过滤（可选）
        if let Some(allow) = restrict_set {
            if !allow.contains(&item.aweme_id) {
                continue;
            }
        }
        if !saved_ids.insert(item.aweme_id.clone()) {
            continue; // 分页重叠去重
        }

        let url = params::video_url(&item.aweme_id);
        // id_only 模式只落 ID_ONLY 占位；否则连 raw_json 一起存为 RETRIEVED
        let raw_json = if id_only {
            None
        } else {
            Some(item.raw_json.as_str())
        };
        db.save_video_raw(
            &item.aweme_id,
            sec_user_id,
            Some(&url),
            item.description.as_deref(),
            raw_json,
            task_id,
            &now,
        )?;
        new_count += 1;
    }

    logln!(
        "Post page processed: {} items, {} new saved, has_more={}",
        items.len(),
        new_count,
        has_more
    );
    Ok(has_more)
}

/// 单条作品（从 aweme_list 解析）
struct PostItem {
    aweme_id: String,
    description: Option<String>,
    raw_json: String,
}

/// 解析 /aweme/post/ 响应：提取 aweme_list 与 has_more
fn parse_post_page(body: &Value) -> anyhow::Result<(Vec<PostItem>, bool)> {
    let has_more = params::explicit_has_more(body)?;
    let items = body
        .get("aweme_list")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|aweme| {
                    let aweme_id = aweme.get("aweme_id").and_then(Value::as_str)?.to_string();
                    Some(PostItem {
                        aweme_id,
                        description: aweme
                            .get("desc")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        raw_json: aweme.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok((items, has_more))
}

/// 解析 /user/profile/other/ 响应中的 user 对象
fn parse_author_profile(body: &Value) -> Option<AuthorProfile> {
    let user = body.get("user")?;
    if !user.is_object() {
        return None;
    }
    let get_str = |key: &str| user.get(key).and_then(Value::as_str).map(str::to_string);
    let get_i64 = |key: &str| user.get(key).and_then(Value::as_i64);
    Some(AuthorProfile {
        uid: get_str("uid"),
        short_id: get_str("short_id"),
        nickname: get_str("nickname"),
        signature: get_str("signature"),
        follower_count: get_i64("follower_count"),
        following_count: get_i64("following_count"),
        aweme_count: get_i64("aweme_count"),
        total_favorited: get_i64("total_favorited"),
        raw_json: Some(user.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_post_page_items_and_has_more() {
        let body = json!({
            "status_code": 0,
            "has_more": 1,
            "max_cursor": 1700000000000i64,
            "aweme_list": [
                { "aweme_id": "111", "desc": "first video" },
                { "aweme_id": "222", "desc": null },
                { "no_id": true }
            ]
        });
        let (items, has_more) = parse_post_page(&body).unwrap();
        assert!(has_more);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].aweme_id, "111");
        assert_eq!(items[0].description.as_deref(), Some("first video"));
        assert_eq!(items[1].description, None);
        // raw_json 保留完整对象
        assert!(items[0].raw_json.contains("first video"));

        // has_more=0 与缺失 aweme_list
        let end = json!({ "has_more": 0 });
        let (items, has_more) = parse_post_page(&end).unwrap();
        assert!(!has_more);
        assert!(items.is_empty());
        assert!(parse_post_page(&json!({ "status_code": 8 })).is_err());
        assert!(parse_post_page(&json!({ "aweme_list": [] })).is_err());
    }

    #[test]
    fn parses_author_profile_from_user_object() {
        let body = json!({
            "status_code": 0,
            "user": {
                "uid": "123",
                "short_id": "0",
                "nickname": "tester",
                "signature": "hi",
                "follower_count": 42,
                "following_count": 7,
                "aweme_count": 10,
                "total_favorited": 1000
            }
        });
        let profile = parse_author_profile(&body).unwrap();
        assert_eq!(profile.nickname.as_deref(), Some("tester"));
        assert_eq!(profile.follower_count, Some(42));
        assert_eq!(profile.aweme_count, Some(10));
        assert!(profile.raw_json.unwrap().contains("tester"));

        // 无 user 对象时返回 None
        assert!(parse_author_profile(&json!({"status_code": 8})).is_none());
    }
}
