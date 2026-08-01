// 流程 B：按关键词搜索采集（Phase 5）
// 步骤：arm CDP 收集器（必须在任何搜索动作之前）→ 导航 /jingxuan → 登录/风控守卫
// → 搜索框输入关键词 + 点击搜索 → 点「视频」tab → 被动捕获 /aweme/v1/web/search/item/
// → 滚动翻页（has_more/cursor + 空转轮数双保险）→ 落库 video_raw（ID_ONLY/RETRIEVED）
// → 串联流程 C 逐视频采集评论。
// 硬规则：aweme_id 以 CDP 响应为主数据源；DOM 提取仅限搜索结果容器内（修历史 P0-1），
// 本实现不做 DOM 回退，避免过期节点污染。

use std::collections::HashSet;
use std::time::Duration;

use anyhow::bail;
use chaser_oxide::{Browser, ChaserPage};
use indicatif::{ProgressBar, ProgressStyle};
use serde_json::Value;

use crate::config::get_config;
use crate::scraper::douyin::cdp::{CollectedResponse, ResponseCollector};
use crate::scraper::douyin::storage::{AuthorProfile, DbHandles, now_timestamp};
use crate::scraper::douyin::{actions, comments, guard, pacing, params, report};
use crate::{logerr, logln};

/// 登录/风控人工处理的最长等待
const BLOCK_CLEAR_MAX_WAIT: Duration = Duration::from_secs(300);
const LOGIN_MAX_WAIT: Duration = Duration::from_secs(300);
/// 等首个视频搜索响应的超时（点视频 tab 后）
const FIRST_RESPONSE_WAIT: Duration = Duration::from_secs(20);
/// 每轮滚动后等新分页响应的超时
const SCROLL_RESPONSE_WAIT: Duration = Duration::from_secs(8);
/// 连续无新响应且无到底标志的容忍轮数
const MAX_IDLE_SCROLL_ROUNDS: u32 = 5;
/// 滚动轮数硬上限（安全阀）
const MAX_SCROLL_ROUNDS: u32 = 200;
/// 每轮滚到底的最大滚轮步数
const SCROLL_STEPS_PER_ROUND: u32 = 20;

/// 搜索框选择器（MCP 实地核对 2026-07-12 有效）
const SEARCH_INPUT: &str = "input[data-e2e=\"searchbar-input\"]";
const SEARCH_BUTTON: &str = "button[data-e2e=\"searchbar-button\"]";
/// 视频 tab 文本（tab 无稳定选择器，按可见文本精确匹配）
const VIDEO_TAB_TEXT: &str = "视频";
/// 到底文案
const NO_MORE_TEXT: &str = "暂时没有更多了";

pub async fn task_scrape_by_keyword(
    _browser: &Browser,
    chaser: &ChaserPage,
    keyword: &str,
    id_only: bool,
    restrict_to_post_ids: Option<Vec<String>>,
    task_id: Option<String>,
) -> anyhow::Result<()> {
    let keyword = keyword.trim();
    if keyword.is_empty() {
        bail!("Empty douyin keyword");
    }

    let config = get_config();
    let mut db = DbHandles::from_config(&config)?;
    if let Some(task_id) = task_id.as_deref() {
        db.start_run(task_id, "by_keyword", keyword, &now_timestamp())?;
    }

    // 作品 ID 白名单（可选）：归一化后用于过滤落库与评论采集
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

    // ===== 硬规则：先 arm 后动作（搜索/切 tab 都会触发目标响应）=====
    let mut collector = ResponseCollector::arm(
        chaser,
        &[params::VIDEO_SEARCH_PATH, params::GENERAL_SEARCH_PATH],
    )
    .await?;

    logln!("Navigating to {}", params::DOUYIN_BASE_URL);
    chaser
        .goto(&format!("{}/jingxuan", params::DOUYIN_BASE_URL))
        .await?;

    guard::ensure_logged_in(chaser, LOGIN_MAX_WAIT).await?;
    guard::ensure_not_blocked(chaser, BLOCK_CLEAR_MAX_WAIT).await?;

    // ===== 输入关键词并搜索 =====
    perform_search(chaser, keyword).await?;
    guard::ensure_not_blocked(chaser, BLOCK_CLEAR_MAX_WAIT).await?;

    // ===== 切「视频」tab（触发 /aweme/v1/web/search/item/ 第一页）=====
    switch_to_video_tab(chaser, keyword).await?;
    guard::ensure_not_blocked(chaser, BLOCK_CLEAR_MAX_WAIT).await?;

    // ===== 第一页 + 滚动翻页 =====
    let mut saved_ids: HashSet<String> = HashSet::new();
    let mut has_more = true;
    let mut reached_api_end = false;
    let mut stop_reason = "not_started";
    let mut idle_rounds: u32 = 0;
    let progress = ProgressBar::new_spinner();
    progress.set_style(
        ProgressStyle::with_template("{spinner:.cyan} {msg} | unique videos: {pos}")
            .unwrap_or_else(|_| ProgressStyle::default_spinner()),
    );
    progress.enable_steady_tick(Duration::from_millis(120));
    progress.set_message(format!("Searching '{keyword}'"));

    if let Some(resp) = collector
        .wait_for_path(params::VIDEO_SEARCH_PATH, FIRST_RESPONSE_WAIT)
        .await
    {
        has_more = process_search_response(
            &resp,
            id_only,
            restrict_set.as_ref(),
            task_id.as_deref(),
            &mut db,
            &mut saved_ids,
        )?;
        reached_api_end = !has_more;
        stop_reason = if has_more {
            "running"
        } else {
            "api_has_more_false"
        };
        progress.set_position(saved_ids.len() as u64);
    } else {
        logerr!("No first /search/item/ response within timeout (login wall or tab click missed?)");
    }

    let mut round: u32 = 0;
    while has_more && round < MAX_SCROLL_ROUNDS {
        round += 1;
        guard::ensure_not_blocked(chaser, BLOCK_CLEAR_MAX_WAIT).await?;

        // 滚到当前内容底部 + 最后一个视频卡片进视口，触发 /search/item/ 下一页
        let reached_bottom =
            actions::scroll_search_for_more(chaser, SCROLL_STEPS_PER_ROUND).await?;
        if !reached_bottom {
            logln!("Scroll round {round}: did not reach bottom (overlay or lazy-load lag?)");
        }
        pacing::between_actions().await;

        let mut got_new_response = false;
        if let Some(resp) = collector
            .wait_for_path(params::VIDEO_SEARCH_PATH, SCROLL_RESPONSE_WAIT)
            .await
        {
            got_new_response = true;
            has_more = process_search_response(
                &resp,
                id_only,
                restrict_set.as_ref(),
                task_id.as_deref(),
                &mut db,
                &mut saved_ids,
            )?;
            reached_api_end = !has_more;
            stop_reason = if has_more {
                "running"
            } else {
                "api_has_more_false"
            };
            progress.set_position(saved_ids.len() as u64);
        }
        // 缓冲里可能还有同批次的额外分页响应；has_more 以最新一条为准
        for resp in collector.drain() {
            if resp.matches(params::VIDEO_SEARCH_PATH) {
                got_new_response = true;
                has_more = process_search_response(
                    &resp,
                    id_only,
                    restrict_set.as_ref(),
                    task_id.as_deref(),
                    &mut db,
                    &mut saved_ids,
                )?;
                reached_api_end = !has_more;
                stop_reason = if has_more {
                    "running"
                } else {
                    "api_has_more_false"
                };
                progress.set_position(saved_ids.len() as u64);
            }
        }

        // 到底判定双保险：has_more=0（响应内）或到底文案（DOM）
        if actions::visible_text_exists(chaser, "body", NO_MORE_TEXT).await? {
            logln!("Reached end marker text: {NO_MORE_TEXT}");
            stop_reason = if reached_api_end {
                "api_has_more_false+dom_end_marker"
            } else {
                "dom_end_marker"
            };
            break;
        }

        // 白名单全部命中即可提前停止翻页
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
                "Scroll round {round}: no new search response ({idle_rounds}/{MAX_IDLE_SCROLL_ROUNDS} idle)"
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

    if round >= MAX_SCROLL_ROUNDS && matches!(stop_reason, "running" | "not_started") {
        logerr!("Hit hard scroll-round limit ({MAX_SCROLL_ROUNDS}); pagination may be incomplete");
        stop_reason = "hard_round_limit";
    }

    logln!(
        "Flow B done for keyword '{keyword}': {} videos saved (id_only={id_only})",
        saved_ids.len()
    );
    progress.finish_with_message(format!(
        "Search finished: {} unique videos observed",
        saved_ids.len()
    ));

    // 停掉流程 B 的收集器再进入流程 C（各自 arm 各自的 path）
    drop(collector);

    // ===== 流程 C：逐视频评论采集 =====
    let mut comment_rows = Vec::new();
    if !id_only {
        let targets: Vec<String> = match restrict_set.as_ref() {
            Some(allow) => allow.iter().cloned().collect(),
            None => saved_ids.iter().cloned().collect(),
        };
        // 白名单直达评论时，搜索未命中也要占位视频行（否则 comment FK 失败）
        let now = now_timestamp();
        for aweme_id in &targets {
            if saved_ids.contains(aweme_id) {
                continue;
            }
            logln!(
                "Whitelist video {aweme_id} not found in search results; creating placeholder for flow C"
            );
            db.ensure_author_exists(UNKNOWN_AUTHOR, &now)?;
            let url = params::video_url(aweme_id);
            db.save_video_raw(
                aweme_id,
                UNKNOWN_AUTHOR,
                Some(&url),
                None,
                None,
                task_id.as_deref(),
                &now,
            )?;
        }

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
                        "by_keyword",
                        keyword,
                        saved_ids.len(),
                        "FAILED",
                        &stats,
                        None,
                    )?;
                    logln!("Failed run report: {}", path.display());
                }
                return Err(error);
            }
            comment_rows.push(format!(
                "| `{aweme_id}` | {} | {} | {} | {} | {} | `{}` | {:.1} |",
                outcome
                    .expected_primary
                    .map_or_else(|| "unknown".to_string(), |v| v.to_string()),
                outcome.primary_saved,
                outcome.reply_saved,
                outcome.failed_expands,
                outcome.scroll_rounds,
                outcome.stop_reason,
                outcome.elapsed_seconds,
            ));
            pacing::between_videos().await;
        }
    }

    if let Some(task_id) = task_id.as_deref() {
        let db_stats = db.video_run_stats(task_id)?;
        let pagination_complete = reached_api_end
            || stop_reason == "dom_end_marker"
            || stop_reason == "api_has_more_false+dom_end_marker"
            || stop_reason == "allowlist_complete";
        let run_status = report::completion_status(pagination_complete, !id_only, &db_stats);
        let details = (!comment_rows.is_empty()).then(|| {
            format!(
                "## Comment pagination evidence\n\n\
                 Counts below are from this execution; the database may retain additional comments from earlier reruns.\n\n\
                 | Video | API primary total | Primary saved | Replies saved | Failed expands | Scroll rounds | Stop reason | Seconds |\n\
                 |---|---:|---:|---:|---:|---:|---|---:|\n{}",
                comment_rows.join("\n")
            )
        });
        db.finish_run(
            task_id,
            run_status,
            saved_ids.len() as i64,
            db_stats.total,
            &now_timestamp(),
        )?;
        let report_path = report::write_keyword_report(
            task_id,
            keyword,
            saved_ids.len(),
            pagination_complete,
            stop_reason,
            &db_stats,
            run_status,
            details.as_deref(),
        )?;
        logln!(
            "Run reconciliation: observed={}, db_rows={}, difference={}; report={}",
            saved_ids.len(),
            db_stats.total,
            db_stats.total - saved_ids.len() as i64,
            report_path.display()
        );
    }

    Ok(())
}

/// 搜索框输入关键词并提交。失败时回退直接导航搜索 URL
/// （站点会把 /jingxuan/search/ 重写为 /search/，不硬编码依赖某一形式）。
async fn perform_search(chaser: &ChaserPage, keyword: &str) -> anyhow::Result<()> {
    let typed = if actions::click_selector(chaser, SEARCH_INPUT).await? {
        pacing::between_actions().await;
        chaser.type_text(keyword).await?;
        pacing::between_actions().await;
        let clicked = actions::click_selector(chaser, SEARCH_BUTTON).await?;
        if !clicked {
            logerr!("Search button not found after typing; falling back to direct navigation");
        }
        clicked
    } else {
        logerr!("Search input not found; falling back to direct navigation");
        false
    };

    if typed {
        // 等 SPA 路由跳到搜索页（新开 tab 或未跳转时走回退导航）
        if wait_for_url_fragment(chaser, "/search/", Duration::from_secs(10)).await? {
            logln!("Search submitted via searchbar");
            return Ok(());
        }
        logerr!("URL did not switch to search page after clicking search; navigating directly");
    }

    let url = format!(
        "{}/search/{}?type=general",
        params::DOUYIN_BASE_URL,
        urlencoding_encode(keyword)
    );
    logln!("Navigating directly to search page: {url}");
    chaser.goto(&url).await?;
    Ok(())
}

/// 点击「视频」tab；点击失效时回退直接导航 type=video URL
async fn switch_to_video_tab(chaser: &ChaserPage, keyword: &str) -> anyhow::Result<()> {
    pacing::between_actions().await;
    // tab 无稳定选择器，按可见文本精确匹配（span 优先，兼容 div 包裹）
    let clicked = actions::click_by_text(chaser, "body", "span,div", VIDEO_TAB_TEXT, true).await?;
    if clicked {
        if wait_for_url_fragment(chaser, "type=video", Duration::from_secs(8)).await? {
            logln!("Switched to video tab");
            return Ok(());
        }
        logerr!("URL did not switch to type=video after tab click; navigating directly");
    } else {
        logerr!("Video tab not found by text; navigating directly");
    }

    let url = format!(
        "{}/search/{}?type=video",
        params::DOUYIN_BASE_URL,
        urlencoding_encode(keyword)
    );
    logln!("Navigating directly to video search: {url}");
    chaser.goto(&url).await?;
    Ok(())
}

/// 轮询等待当前 URL 包含指定片段
async fn wait_for_url_fragment(
    chaser: &ChaserPage,
    fragment: &str,
    max_wait: Duration,
) -> anyhow::Result<bool> {
    let deadline = tokio::time::Instant::now() + max_wait;
    loop {
        if let Some(url) = chaser.url().await? {
            if url.contains(fragment) {
                return Ok(true);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// 最小 percent-encode（仅路径段需要的字符；关键词多为中文/字母数字）
fn urlencoding_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 处理一条 /search/item/ 响应：落库命中的视频，返回 has_more
fn process_search_response(
    resp: &CollectedResponse,
    id_only: bool,
    restrict_set: Option<&HashSet<String>>,
    task_id: Option<&str>,
    db: &mut DbHandles,
    saved_ids: &mut HashSet<String>,
) -> anyhow::Result<bool> {
    let (items, has_more) = parse_video_search_page(&resp.body)?;
    let now = now_timestamp();

    let mut new_count = 0usize;
    for item in &items {
        if let Some(allow) = restrict_set {
            if !allow.contains(&item.aweme_id) {
                continue;
            }
        }
        if !saved_ids.insert(item.aweme_id.clone()) {
            continue; // 分页重叠去重
        }

        let url = params::video_url(&item.aweme_id);
        if let Some(profile) = item.author_profile.as_ref() {
            db.save_author_profile(&item.sec_user_id, profile, &now)?;
        }
        let raw_json = if id_only {
            None
        } else {
            Some(item.raw_json.as_str())
        };
        db.save_video_raw(
            &item.aweme_id,
            &item.sec_user_id,
            Some(&url),
            item.description.as_deref(),
            raw_json,
            task_id,
            &now,
        )?;
        new_count += 1;
    }

    logln!(
        "Search page processed: {} items, {} new saved, has_more={}",
        items.len(),
        new_count,
        has_more
    );
    Ok(has_more)
}

/// 单条搜索结果（从 data[].aweme_info 解析）
struct SearchItem {
    aweme_id: String,
    /// 作者 sec_uid；响应缺失时用占位（外键要求非空）
    sec_user_id: String,
    description: Option<String>,
    raw_json: String,
    author_profile: Option<AuthorProfile>,
}

/// 作者缺失时的占位 sec_user_id（搜索结果理论上都带 author，防御性兜底）
const UNKNOWN_AUTHOR: &str = "UNKNOWN";

/// 解析 /aweme/v1/web/search/item/ 响应：
/// 结果路径 $.data[].aweme_info（reference 已验证），分页字段 $.has_more。
fn parse_video_search_page(body: &Value) -> anyhow::Result<(Vec<SearchItem>, bool)> {
    let has_more = params::explicit_has_more(body)?;
    let items = body
        .get("data")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|entry| {
                    let aweme = entry.get("aweme_info")?;
                    let aweme_id = aweme.get("aweme_id").and_then(Value::as_str)?.to_string();
                    let author = aweme.get("author");
                    let sec_user_id = author
                        .and_then(|a| a.get("sec_uid"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(UNKNOWN_AUTHOR)
                        .to_string();
                    let author_profile = author.map(|author| AuthorProfile {
                        uid: author
                            .get("uid")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        short_id: author
                            .get("short_id")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        nickname: author
                            .get("nickname")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        signature: author
                            .get("signature")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        follower_count: author.get("follower_count").and_then(Value::as_i64),
                        following_count: author.get("following_count").and_then(Value::as_i64),
                        aweme_count: author.get("aweme_count").and_then(Value::as_i64),
                        total_favorited: author.get("total_favorited").and_then(Value::as_i64),
                        raw_json: Some(author.to_string()),
                    });
                    Some(SearchItem {
                        aweme_id,
                        sec_user_id,
                        description: aweme
                            .get("desc")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        raw_json: aweme.to_string(),
                        author_profile,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok((items, has_more))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_video_search_page() {
        let body = json!({
            "status_code": 0,
            "has_more": 1,
            "cursor": 16,
            "data": [
                {
                    "aweme_info": {
                        "aweme_id": "7654514480117796130",
                        "desc": "first result",
                        "author": {
                            "sec_uid": "MS4wLjABAAAAxyz",
                            "nickname": "Health Account",
                            "aweme_count": 321
                        }
                    }
                },
                // author 缺失 → 占位
                { "aweme_info": { "aweme_id": "222" } },
                // 非视频卡（无 aweme_info）→ 跳过
                { "card_unique_name": "user" }
            ]
        });
        let (items, has_more) = parse_video_search_page(&body).unwrap();
        assert!(has_more);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].aweme_id, "7654514480117796130");
        assert_eq!(items[0].sec_user_id, "MS4wLjABAAAAxyz");
        assert_eq!(items[0].description.as_deref(), Some("first result"));
        assert_eq!(
            items[0]
                .author_profile
                .as_ref()
                .and_then(|p| p.nickname.as_deref()),
            Some("Health Account")
        );
        assert!(items[0].raw_json.contains("first result"));
        assert_eq!(items[1].sec_user_id, UNKNOWN_AUTHOR);

        // has_more=0 与缺失 data
        let end = json!({ "has_more": 0 });
        let (items, has_more) = parse_video_search_page(&end).unwrap();
        assert!(!has_more);
        assert!(items.is_empty());
        assert!(parse_video_search_page(&json!({ "status_code": 8 })).is_err());
        assert!(parse_video_search_page(&json!({ "data": [] })).is_err());
    }

    #[test]
    fn percent_encodes_keyword() {
        assert_eq!(urlencoding_encode("abc-123"), "abc-123");
        assert_eq!(urlencoding_encode("深圳"), "%E6%B7%B1%E5%9C%B3");
        assert_eq!(urlencoding_encode("a b"), "a%20b");
    }
}
