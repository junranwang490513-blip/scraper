// 流程 C：直达视频评论采集（Phase 4）
// 步骤：arm CDP 收集器 →（必须在导航前，修历史 P0-2）→ 导航 /video/<aweme_id>
// → 登录/风控守卫 → 打开评论面板 → 滚动翻页（cursor/has_more）
// → 二级评论「展开N条回复→展开更多→收起」状态机（明确失败立即跳过，零进展≤3）
// → 完成度判定：只有持久化一级评论数 ≥ API total 且无失败展开才 COMMENTS_COMPLETE（修历史 P1）。

use std::collections::HashSet;
use std::time::Duration;

use anyhow::Context;
use chaser_oxide::ChaserPage;
use serde_json::Value;

use crate::scraper::douyin::cdp::{CollectedResponse, ResponseCollector};
use crate::scraper::douyin::storage::{self, DbHandles, now_timestamp};
use crate::scraper::douyin::{actions, estimate, guard, pacing, params};
use crate::{logerr, logln};

/// 登录/风控人工处理的最长等待
const BLOCK_CLEAR_MAX_WAIT: Duration = Duration::from_secs(300);
const LOGIN_MAX_WAIT: Duration = Duration::from_secs(300);
/// 等首个评论列表响应的超时
const FIRST_RESPONSE_WAIT: Duration = Duration::from_secs(20);
/// 每轮滚动后等新评论分页响应的超时
const SCROLL_RESPONSE_WAIT: Duration = Duration::from_secs(8);
/// 点击展开后等回复响应的超时
const REPLY_RESPONSE_WAIT: Duration = Duration::from_secs(6);
/// 连续无新响应的容忍轮数
const MAX_IDLE_SCROLL_ROUNDS: u32 = 5;
/// 滚动轮数硬上限（安全阀）
const MAX_SCROLL_ROUNDS: u32 = 500;
/// 单个母评论无响应/零新增重试上限（含首次共 3 次尝试）
const MAX_EXPAND_RETRIES: u32 = 3;
/// 连续多少个视频完全拿不到评论响应时停止整个批次。
const MAX_SUSPICIOUS_EMPTY_VIDEOS: u32 = 2;

/// 评论面板容器（data-e2e 属性，最稳定）
const COMMENT_PANEL: &str = "[data-e2e=\"comment-list\"]";
/// 评论图标（面板未开时点击打开）
const COMMENT_ICON: &str = "[data-e2e=\"feed-comment-icon\"]";
/// 展开回复按钮文本（两种 class，按文本匹配）
const EXPAND_BTN_PATTERN: &str = r"^展开\d+条回复$";
const EXPAND_MORE_TEXT: &str = "展开更多";
const NO_MORE_TEXT: &str = "暂时没有更多";
const TOAST_SELECTOR: &str = "[data-e2e=\"toast\"]";
const TOAST_FAIL_TEXT: &str = "展开回复失败";

/// 单个视频评论采集结果
#[derive(Debug)]
pub struct CommentOutcome {
    /// 已持久化一级评论数
    pub primary_saved: usize,
    /// 已持久化二级评论数
    pub reply_saved: usize,
    /// API 报告的一级评论总数（total，取所见最大值）
    pub expected_primary: Option<i64>,
    /// 展开失败（重试耗尽）的母评论数
    pub failed_expands: usize,
    /// 最终写入的状态
    pub status: &'static str,
    /// 本视频评论采集墙钟时间（秒），用于后续形成真实平均值。
    pub elapsed_seconds: f64,
    /// 评论主循环实际执行的滚动轮数。
    pub scroll_rounds: u32,
    /// 可审计的停止原因：API/DOM 到底、连续空转或硬上限。
    pub stop_reason: &'static str,
}

/// 跨视频空响应断路器。即使风控 DOM 改版，也不会让整批视频持续空转。
#[derive(Debug, Default)]
pub struct EmptyResponseCircuitBreaker {
    consecutive: u32,
}

impl EmptyResponseCircuitBreaker {
    pub fn observe(&mut self, aweme_id: &str, outcome: &CommentOutcome) -> anyhow::Result<()> {
        let suspicious = outcome.primary_saved == 0
            && outcome.reply_saved == 0
            && outcome.expected_primary.is_none()
            && outcome.stop_reason == "idle_round_limit";

        if !suspicious {
            self.consecutive = 0;
            return Ok(());
        }

        self.consecutive += 1;
        logerr!(
            "Suspicious empty comment result for video {aweme_id} ({}/{MAX_SUSPICIOUS_EMPTY_VIDEOS} consecutive)",
            self.consecutive
        );
        if self.consecutive >= MAX_SUSPICIOUS_EMPTY_VIDEOS {
            anyhow::bail!(
                "Stopping batch after {} consecutive videos returned no usable comment response; possible risk control or browser-session failure",
                self.consecutive
            );
        }
        Ok(())
    }
}

/// 采集单个视频的全部一二级评论并写库，最后推进视频状态机。
/// 前置：调用方已确保视频行存在（ID_ONLY/RETRIEVED 均可）。
pub async fn task_collect_comments(
    chaser: &ChaserPage,
    db: &mut DbHandles,
    aweme_id_input: &str,
) -> anyhow::Result<CommentOutcome> {
    let started = std::time::Instant::now();
    let Some(aweme_id) = params::normalize_aweme_id(aweme_id_input) else {
        anyhow::bail!("Invalid douyin aweme id: '{aweme_id_input}'");
    };

    // ===== 硬规则：先 arm 后导航（页面可能在加载期间预拉评论，修历史 P0-2）=====
    let mut collector = ResponseCollector::arm(
        chaser,
        &[params::COMMENT_LIST_PATH, params::COMMENT_REPLY_PATH],
    )
    .await?;

    let video_url = params::video_url(&aweme_id);
    logln!("Navigating to video: {video_url}");
    chaser.goto(&video_url).await?;

    guard::ensure_logged_in(chaser, LOGIN_MAX_WAIT).await?;
    guard::ensure_not_blocked(chaser, BLOCK_CLEAR_MAX_WAIT).await?;

    // 首次进入 feed 模式可能有「我知道了」引导弹窗
    let _ = actions::click_by_text(chaser, "body", "button,span", "我知道了", true).await;

    // 打开评论面板（部分布局默认已开）
    if !actions::wait_for_selector(chaser, COMMENT_PANEL, Duration::from_secs(5)).await? {
        logln!("Comment panel not visible; clicking comment icon");
        if !actions::click_selector(chaser, COMMENT_ICON).await? {
            logerr!("Comment icon not found for {aweme_id}");
        }
        if !actions::wait_for_selector(chaser, COMMENT_PANEL, Duration::from_secs(10)).await? {
            // 面板打不开：无评论区或页面异常，按 PARTIAL 处理留待重跑
            let now = now_timestamp();
            db.update_video_status(&aweme_id, storage::STATUS_COMMENTS_PARTIAL, &now)?;
            anyhow::bail!("Comment panel did not open for {aweme_id}");
        }
    }

    // UI 评论数（仅日志验证用，取当前视频 action bar，修历史 P1-1 的取数来源）
    if let Some(ui_count) = read_ui_comment_count(chaser).await? {
        logln!("UI comment count (action bar): {ui_count}");
    }

    let mut state = CollectState::new(aweme_id.clone());

    // 首批评论响应（打开面板即触发）
    if let Some(resp) = collector
        .wait_for_path(params::COMMENT_LIST_PATH, FIRST_RESPONSE_WAIT)
        .await
    {
        state.process_response(&resp, db)?;
        if let Some(expected) = state.expected_primary.filter(|value| *value >= 0) {
            logln!(
                "Time estimate: {} (historical 730-saved-comment / 3.7-minute run was PARTIAL; replies, idle waits, or risk control can take longer)",
                estimate::format_estimate(expected as u64, 1)
            );
        }
    } else {
        logerr!("No first comment/list response within timeout for {aweme_id}");
        if collector.empty_primary_comment_body_count() > 0 {
            guard::ensure_not_blocked_after_empty_body(chaser, BLOCK_CLEAR_MAX_WAIT)
                .await
                .with_context(|| {
                    format!("Risk-control check failed after empty comment response for {aweme_id}")
                })?;
        }
    }

    // 风控/登录墙等 guard 错误必须立即向上传播，不得继续操作下一个视频。
    run_collection_loop(chaser, &mut collector, &mut state, db).await?;

    // ===== 完成度判定（只有持久化数满足预期才 COMPLETE，修历史 P1）=====
    let mut outcome = state.finalize(db)?;
    outcome.elapsed_seconds = started.elapsed().as_secs_f64();
    let saved_total = outcome.primary_saved + outcome.reply_saved;
    let comments_per_minute = if outcome.elapsed_seconds > 0.0 {
        saved_total as f64 * 60.0 / outcome.elapsed_seconds
    } else {
        0.0
    };
    logln!(
        "Comments done for {aweme_id}: primary={}, replies={}, expected_primary={:?}, failed_expands={}, status={}, rounds={}, stop_reason={}, elapsed={:.1}s, throughput={:.1} comments/min",
        outcome.primary_saved,
        outcome.reply_saved,
        outcome.expected_primary,
        outcome.failed_expands,
        outcome.status,
        outcome.scroll_rounds,
        outcome.stop_reason,
        outcome.elapsed_seconds,
        comments_per_minute
    );
    Ok(outcome)
}

/// 评论主循环：展开可见二级评论 → 收响应 → 滚动面板翻页，直到到底/空转/上限
async fn run_collection_loop(
    chaser: &ChaserPage,
    collector: &mut ResponseCollector,
    state: &mut CollectState,
    db: &mut DbHandles,
) -> anyhow::Result<()> {
    let mut idle_rounds: u32 = 0;
    let mut round: u32 = 0;
    let mut scroll_actions: u32 = 0;
    while round < MAX_SCROLL_ROUNDS {
        round += 1;
        guard::ensure_not_blocked(chaser, BLOCK_CLEAR_MAX_WAIT)
            .await
            .with_context(|| format!("Risk-control check failed in comment round {round}"))?;

        // 展开当前视口内所有母评论的回复（含「展开更多」续点与失败重试）
        expand_visible_replies(chaser, collector, state, db)
            .await
            .with_context(|| format!("Reply expansion failed in comment round {round}"))?;

        // 收取本轮所有已到的评论响应
        let mut got_new = state.drain_and_process(collector, db)?;

        // 到底判定
        if !state.has_more {
            logln!("Comment pagination reached API end (has_more=false)");
            state.reached_end = true;
            state.stop_reason = "api_has_more_false";
            break;
        }
        if actions::visible_text_exists(chaser, COMMENT_PANEL, NO_MORE_TEXT)
            .await
            .with_context(|| format!("End-of-comments check failed in round {round}"))?
        {
            logln!("Comment pagination reached DOM end marker: {NO_MORE_TEXT}");
            state.reached_end = true;
            state.stop_reason = "dom_end_marker";
            break;
        }

        // 面板内滚动一屏触发下一页
        scroll_actions += 1;
        actions::scroll_container(chaser, COMMENT_PANEL, 800)
            .await
            .with_context(|| format!("Comment-panel scroll failed in round {round}"))?;
        pacing::between_actions().await;

        if let Some(resp) = collector
            .wait_for_path(params::COMMENT_LIST_PATH, SCROLL_RESPONSE_WAIT)
            .await
        {
            got_new |= state.process_response(&resp, db)?;
            if !state.has_more {
                logln!("Comment pagination reached API end after scroll (has_more=false)");
                state.reached_end = true;
                state.stop_reason = "api_has_more_false";
                break;
            }
        }

        if got_new {
            idle_rounds = 0;
        } else {
            idle_rounds += 1;
            logln!(
                "Comment scroll round {round}: no new response ({idle_rounds}/{MAX_IDLE_SCROLL_ROUNDS} idle)"
            );
            if idle_rounds >= MAX_IDLE_SCROLL_ROUNDS {
                logerr!(
                    "No new comment responses after {MAX_IDLE_SCROLL_ROUNDS} idle rounds; stopping"
                );
                state.stop_reason = "idle_round_limit";
                break;
            }
        }
    }
    state.scroll_rounds = scroll_actions;
    let hit_hard_limit = round >= MAX_SCROLL_ROUNDS && state.stop_reason == "unknown";

    // 收尾：最后一轮展开 + 清空缓冲
    expand_visible_replies(chaser, collector, state, db)
        .await
        .context("Final reply expansion failed")?;
    state.drain_and_process(collector, db)?;
    // 迟到的最后一页比空转/硬上限更强：明确 API 到底必须覆盖推测性停止原因。
    if !state.has_more {
        state.reached_end = true;
        state.stop_reason = "api_has_more_false";
    } else if hit_hard_limit {
        logerr!("Hit hard comment scroll-round limit ({MAX_SCROLL_ROUNDS})");
        state.stop_reason = "hard_round_limit";
    }
    Ok(())
}

/// 采集过程状态
struct CollectState {
    aweme_id: String,
    saved_primary: HashSet<String>,
    saved_reply: HashSet<String>,
    /// API total（一级评论总数），取所见最大值
    expected_primary: Option<i64>,
    has_more: bool,
    reached_end: bool,
    failed_expands: usize,
    scroll_rounds: u32,
    stop_reason: &'static str,
}

impl CollectState {
    fn new(aweme_id: String) -> Self {
        Self {
            aweme_id,
            saved_primary: HashSet::new(),
            saved_reply: HashSet::new(),
            expected_primary: None,
            has_more: true,
            reached_end: false,
            failed_expands: 0,
            scroll_rounds: 0,
            stop_reason: "unknown",
        }
    }

    /// 处理一条评论响应（一级或二级），落库并更新分页状态
    fn process_response(
        &mut self,
        resp: &CollectedResponse,
        db: &mut DbHandles,
    ) -> anyhow::Result<bool> {
        let now = now_timestamp();
        // 二级 path 是一级 path 的扩展，必须先判 reply
        if resp.matches(params::COMMENT_REPLY_PATH) {
            let fallback_parent = query_param(&resp.url, "comment_id");
            let items = parse_reply_page(&resp.body, fallback_parent.as_deref());
            let mut new_count = 0usize;
            for item in items {
                if !self.saved_reply.insert(item.cid.clone()) {
                    continue;
                }
                db.save_comment_raw(
                    &item.cid,
                    &self.aweme_id,
                    item.parent_cid.as_deref(),
                    &item.raw_json,
                    &now,
                )?;
                new_count += 1;
            }
            logln!("Reply page processed: {new_count} new replies saved");
            return Ok(false);
        } else {
            let page = parse_comment_list_page(&resp.body)?;
            // feed 会预载相邻视频；空页无法从 body 判断归属，必须同时使用请求 URL。
            let url_aweme_id = query_param(&resp.url, "aweme_id");
            let belongs_to_other = url_aweme_id
                .as_deref()
                .into_iter()
                .chain(page.aweme_id.as_deref())
                .any(|id| id != self.aweme_id);
            if belongs_to_other {
                logln!(
                    "Skipping comment page for other video: url={url_aweme_id:?}, body={:?}",
                    page.aweme_id
                );
                return Ok(false);
            }
            if url_aweme_id.is_none() && page.aweme_id.is_none() {
                logerr!("Skipping comment page with unknown video ownership");
                return Ok(false);
            }
            let mut new_count = 0usize;
            for item in &page.items {
                if !self.saved_primary.insert(item.cid.clone()) {
                    continue;
                }
                db.save_comment_raw(&item.cid, &self.aweme_id, None, &item.raw_json, &now)?;
                new_count += 1;
            }
            self.has_more = page.has_more;
            if let Some(total) = page.total {
                self.expected_primary = Some(self.expected_primary.unwrap_or(0).max(total));
            }
            logln!(
                "Comment page processed: {} items, {new_count} new, has_more={}, total={:?}",
                page.items.len(),
                page.has_more,
                page.total
            );
        }
        Ok(true)
    }

    /// 清空 collector 缓冲并处理，返回是否有新响应
    fn drain_and_process(
        &mut self,
        collector: &mut ResponseCollector,
        db: &mut DbHandles,
    ) -> anyhow::Result<bool> {
        let mut got_primary_page = false;
        for resp in collector.drain() {
            got_primary_page |= self.process_response(&resp, db)?;
        }
        Ok(got_primary_page)
    }

    /// 完成度判定并写视频状态
    fn finalize(self, db: &mut DbHandles) -> anyhow::Result<CommentOutcome> {
        let primary_saved = self.saved_primary.len();
        let reply_saved = self.saved_reply.len();
        let durable_primary = db.count_primary_comments(&self.aweme_id)? as usize;

        let status = match (durable_primary, self.expected_primary) {
            // 无评论：API total=0 或全程无任何评论且正常到底
            (0, Some(0)) => storage::STATUS_COMMENTS_EMPTY,
            (0, None) if self.reached_end => storage::STATUS_COMMENTS_EMPTY,
            // 有预期但一条没存 → PARTIAL（历史 P1 场景）
            (0, _) => storage::STATUS_COMMENTS_PARTIAL,
            // 只有：正常到底 + 无失败展开 + 持久化一级数 ≥ API total 才算完成
            (n, expected) => {
                let count_ok = expected.is_none_or(|t| n as i64 >= t);
                if self.reached_end && self.failed_expands == 0 && count_ok {
                    storage::STATUS_COMMENTS_COMPLETE
                } else {
                    storage::STATUS_COMMENTS_PARTIAL
                }
            }
        };

        let now = now_timestamp();
        db.update_video_status(&self.aweme_id, status, &now)?;

        // 重跑时 DB 可以包含本轮未再次见到的历史评论；只有 DB 少于本轮内存计数才异常。
        let db_count = db.count_comments(&self.aweme_id)?;
        let in_memory_count = (primary_saved + reply_saved) as i64;
        if db_count < in_memory_count {
            logerr!(
                "DB comment count ({db_count}) is below in-memory count ({in_memory_count}); check persistence"
            );
        } else if db_count > in_memory_count {
            logln!(
                "DB includes {} comment(s) retained from earlier runs",
                db_count - in_memory_count
            );
        }

        Ok(CommentOutcome {
            primary_saved,
            reply_saved,
            expected_primary: self.expected_primary,
            failed_expands: self.failed_expands,
            status,
            elapsed_seconds: 0.0,
            scroll_rounds: self.scroll_rounds,
            stop_reason: self.stop_reason,
        })
    }
}

/// 展开当前视口内所有「展开N条回复」按钮，逐个走
/// 展开 →（展开更多）* → 收起 的状态机；明确 toast 失败立即跳过，零进展超限后继续下一个。
async fn expand_visible_replies(
    chaser: &ChaserPage,
    collector: &mut ResponseCollector,
    state: &mut CollectState,
    db: &mut DbHandles,
) -> anyhow::Result<()> {
    // skip 用于跳过本轮已判定失败的按钮（失败按钮仍留在 DOM 里）
    let mut skip: u32 = 0;
    loop {
        guard::ensure_not_blocked(chaser, BLOCK_CLEAR_MAX_WAIT)
            .await
            .with_context(|| {
                format!("Risk-control check failed while expanding replies (skip={skip})")
            })?;

        let mut expanded = false;
        for attempt in 1..=MAX_EXPAND_RETRIES {
            if !actions::click_by_text_regex(
                chaser,
                COMMENT_PANEL,
                "button",
                EXPAND_BTN_PATTERN,
                skip,
            )
            .await
            .with_context(|| {
                format!(
                    "Initial reply-button click failed (skip={skip}, attempt={attempt}/{MAX_EXPAND_RETRIES})"
                )
            })?
            {
                return Ok(()); // 视口内没有更多展开按钮
            }

            if let Some(resp) = collector
                .wait_for_path(params::COMMENT_REPLY_PATH, REPLY_RESPONSE_WAIT)
                .await
            {
                let replies_before = state.saved_reply.len();
                state.process_response(&resp, db)?;
                let new_replies = state.saved_reply.len().saturating_sub(replies_before);
                if new_replies > 0 {
                    expanded = true;
                    break;
                }
                logln!("Reply response made no progress, attempt {attempt}/{MAX_EXPAND_RETRIES}");
            }

            // 明确失败通常表示页面计数已过期、回复被删或不可见；继续点只会重复 toast。
            if toast_says_expand_failed(chaser)
                .await
                .with_context(|| {
                    format!(
                        "Reply-failure toast check failed (skip={skip}, attempt={attempt}/{MAX_EXPAND_RETRIES})"
                    )
                })?
            {
                logerr!("Expand replies failed (toast); skipping this parent comment");
                break;
            } else {
                logln!(
                    "No usable reply progress after expand click, attempt {attempt}/{MAX_EXPAND_RETRIES}"
                );
            }
            pacing::between_actions().await;
        }

        if !expanded {
            // 重试耗尽：记失败，跳过该按钮继续后面的母评论
            state.failed_expands += 1;
            skip += 1;
            logerr!(
                "Giving up expanding one parent comment (failed_expands={})",
                state.failed_expands
            );
            continue;
        }

        // 「展开更多」续点直到消失（出现「收起」即该母评论完成）。
        // 关键：每批回复加载后按钮会被推到视口外，必须先 scrollIntoView 再点击，
        // 否则 click_human 拿到视口外坐标点击无效（历史 bug：>10 条回复展开不全）。
        expand_more_until_done(chaser, collector, state, db)
            .await
            .with_context(|| {
                format!("Expand-more loop failed after initial button (skip={skip})")
            })?;
    }
}

/// 「展开更多」循环：滚进视口 → 点击 → 等回复响应，重复直到按钮消失。
/// 单次点击无响应或零新增时重试≤3；明确 toast 失败立即放弃该母评论剩余回复。
async fn expand_more_until_done(
    chaser: &ChaserPage,
    collector: &mut ResponseCollector,
    state: &mut CollectState,
    db: &mut DbHandles,
) -> anyhow::Result<()> {
    const EXPAND_MORE_PATTERN: &str = r"^展开更多$";
    // 安全阀：单个母评论最多续点 200 次（200 批 × 每批若干条，足够覆盖热评）
    const MAX_EXPAND_MORE_CLICKS: u32 = 200;

    let mut clicks: u32 = 0;
    let mut retries: u32 = 0;
    while clicks < MAX_EXPAND_MORE_CLICKS {
        guard::ensure_not_blocked(chaser, BLOCK_CLEAR_MAX_WAIT)
            .await
            .with_context(|| format!("Risk-control check failed in expand-more click {clicks}"))?;

        // 先把按钮滚到视口中央（不存在即该母评论已全部展开）
        if !actions::scroll_into_view_by_text_regex(
            chaser,
            COMMENT_PANEL,
            "button",
            EXPAND_MORE_PATTERN,
            0,
        )
        .await
        .with_context(|| format!("Expand-more scroll-into-view failed at click {clicks}"))?
        {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(300)).await;

        if !actions::click_by_text_regex(chaser, COMMENT_PANEL, "button", EXPAND_MORE_PATTERN, 0)
            .await
            .with_context(|| format!("Expand-more click failed at click {clicks}"))?
        {
            // 滚动后仍点不到（布局抖动），下轮重试
            retries += 1;
            if retries >= MAX_EXPAND_RETRIES {
                logerr!(
                    "Expand-more button not clickable after {MAX_EXPAND_RETRIES} tries; giving up"
                );
                state.failed_expands += 1;
                return Ok(());
            }
            pacing::between_actions().await;
            continue;
        }
        clicks += 1;

        if let Some(resp) = collector
            .wait_for_path(params::COMMENT_REPLY_PATH, REPLY_RESPONSE_WAIT)
            .await
        {
            let replies_before = state.saved_reply.len();
            state.process_response(&resp, db)?;
            let new_replies = state.saved_reply.len().saturating_sub(replies_before);
            if record_reply_progress(&mut retries, new_replies) {
                pacing::between_actions().await;
                continue;
            }

            if toast_says_expand_failed(chaser)
                .await
                .with_context(|| format!("Expand-more toast check failed at click {clicks}"))?
            {
                logerr!("Expand-more failed (toast); remaining replies of this comment skipped");
                state.failed_expands += 1;
                return Ok(());
            }
            logln!(
                "Reply response made no progress after expand-more click, retry {retries}/{MAX_EXPAND_RETRIES}"
            );
            if retries >= MAX_EXPAND_RETRIES {
                logerr!(
                    "Expand-more produced no new replies after {MAX_EXPAND_RETRIES} tries; remaining replies skipped"
                );
                state.failed_expands += 1;
                return Ok(());
            }
        } else {
            retries += 1;
            if toast_says_expand_failed(chaser)
                .await
                .with_context(|| format!("Expand-more toast check failed at click {clicks}"))?
            {
                logerr!("Expand-more failed (toast); remaining replies of this comment skipped");
                state.failed_expands += 1;
                return Ok(());
            } else {
                logln!(
                    "No reply response after expand-more click, retry {retries}/{MAX_EXPAND_RETRIES}"
                );
            }
            if retries >= MAX_EXPAND_RETRIES {
                logerr!("Expand-more retries exhausted; remaining replies of this comment skipped");
                state.failed_expands += 1;
                return Ok(());
            }
        }
        pacing::between_actions().await;
    }
    logerr!("Hit expand-more click limit ({MAX_EXPAND_MORE_CLICKS}); moving on");
    Ok(())
}

/// 二级响应只有带来新回复才算进展；重复页不能把重试计数清零。
fn record_reply_progress(retries: &mut u32, new_replies: usize) -> bool {
    if new_replies > 0 {
        *retries = 0;
        true
    } else {
        *retries += 1;
        false
    }
}

/// 失败 toast 检测：[data-e2e="toast"] 且文本含「展开回复失败」
async fn toast_says_expand_failed(chaser: &ChaserPage) -> anyhow::Result<bool> {
    let script = format!(
        r#"(() => {{
            for (const el of document.querySelectorAll('{TOAST_SELECTOR}')) {{
                if ((el.textContent || '').includes('{TOAST_FAIL_TEXT}')) return true;
            }}
            return false;
        }})()"#
    );
    Ok(chaser
        .evaluate(&script)
        .await?
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

/// 读当前视频 action bar 的 UI 评论数（万 → *10000），仅用于日志验证
async fn read_ui_comment_count(chaser: &ChaserPage) -> anyhow::Result<Option<i64>> {
    let script = format!(
        r#"(() => {{
            const icon = document.querySelector('{COMMENT_ICON}');
            if (!icon) return null;
            const t = (icon.textContent || '').trim();
            const m = t.match(/([\d.]+)(万)?/);
            if (!m) return null;
            const n = parseFloat(m[1]);
            return Math.round(m[2] ? n * 10000 : n);
        }})()"#
    );
    Ok(chaser.evaluate(&script).await?.and_then(|v| v.as_i64()))
}

/// 单条评论
struct CommentItem {
    cid: String,
    parent_cid: Option<String>,
    raw_json: String,
}

struct CommentPage {
    items: Vec<CommentItem>,
    has_more: bool,
    total: Option<i64>,
    /// 响应归属的视频（feed 模式可能预载相邻视频的评论）
    aweme_id: Option<String>,
}

/// 解析 /comment/list/ 一级评论响应
fn parse_comment_list_page(body: &Value) -> anyhow::Result<CommentPage> {
    let has_more = params::explicit_has_more(body)?;
    let total = body.get("total").and_then(Value::as_i64);
    let items: Vec<CommentItem> = body
        .get("comments")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|c| {
                    let cid = c.get("cid").and_then(Value::as_str)?.to_string();
                    Some(CommentItem {
                        cid,
                        parent_cid: None,
                        raw_json: c.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let aweme_id = items
        .first()
        .and_then(|_| body.get("comments"))
        .and_then(Value::as_array)
        .and_then(|l| l.first())
        .and_then(|c| c.get("aweme_id"))
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok(CommentPage {
        items,
        has_more,
        total,
        aweme_id,
    })
}

/// 解析 /comment/list/reply/ 二级评论响应。
/// parent 优先取每条的 reply_id（指向母评论），缺失时回退请求 URL 的 comment_id。
fn parse_reply_page(body: &Value, fallback_parent: Option<&str>) -> Vec<CommentItem> {
    body.get("comments")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|c| {
                    let cid = c.get("cid").and_then(Value::as_str)?.to_string();
                    let parent = c
                        .get("reply_id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty() && *s != "0")
                        .map(str::to_string)
                        .or_else(|| fallback_parent.map(str::to_string));
                    Some(CommentItem {
                        cid,
                        parent_cid: parent,
                        raw_json: c.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 从 URL 提取 query 参数值
fn query_param(url: &str, key: &str) -> Option<String> {
    let query = url.split('?').nth(1)?.split('#').next()?;
    for pair in query.split('&') {
        let mut it = pair.splitn(2, '=');
        if it.next() == Some(key) {
            return it.next().filter(|v| !v.is_empty()).map(str::to_string);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_comment_list_page() {
        let body = json!({
            "status_code": 0,
            "has_more": 1,
            "cursor": 10,
            "total": 42,
            "comments": [
                { "cid": "c1", "aweme_id": "999", "text": "first" },
                { "cid": "c2", "aweme_id": "999" },
                { "no_cid": true }
            ]
        });
        let page = parse_comment_list_page(&body).unwrap();
        assert!(page.has_more);
        assert_eq!(page.total, Some(42));
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].cid, "c1");
        assert!(page.items[0].parent_cid.is_none());
        assert_eq!(page.aweme_id.as_deref(), Some("999"));

        let end = parse_comment_list_page(&json!({ "has_more": 0, "total": 0 })).unwrap();
        assert!(!end.has_more);
        assert!(parse_comment_list_page(&json!({ "status_code": 8 })).is_err());
        assert!(parse_comment_list_page(&json!({ "comments": [] })).is_err());
        assert!(end.items.is_empty());
        assert_eq!(end.total, Some(0));
    }

    #[test]
    fn parses_reply_page_with_parent_fallback() {
        // reply_id 存在时优先
        let body = json!({
            "comments": [
                { "cid": "r1", "reply_id": "c1" },
                { "cid": "r2", "reply_id": "0" }
            ]
        });
        let items = parse_reply_page(&body, Some("cX"));
        assert_eq!(items[0].parent_cid.as_deref(), Some("c1"));
        // reply_id="0" 视为缺失，回退 URL comment_id
        assert_eq!(items[1].parent_cid.as_deref(), Some("cX"));
    }

    #[test]
    fn extracts_query_param() {
        let url = "https://www-hj.douyin.com/aweme/v1/web/comment/list/reply/?item_id=1&comment_id=777&cursor=0";
        assert_eq!(query_param(url, "comment_id").as_deref(), Some("777"));
        assert_eq!(query_param(url, "missing"), None);
        assert_eq!(query_param("https://x.com/no-query", "a"), None);
    }

    #[test]
    fn zero_new_reply_pages_exhaust_retries_instead_of_resetting_them() {
        let mut retries = 0;
        assert!(!record_reply_progress(&mut retries, 0));
        assert_eq!(retries, 1);
        assert!(!record_reply_progress(&mut retries, 0));
        assert_eq!(retries, 2);
        assert!(!record_reply_progress(&mut retries, 0));
        assert_eq!(retries, MAX_EXPAND_RETRIES);

        assert!(record_reply_progress(&mut retries, 2));
        assert_eq!(retries, 0);
    }

    #[test]
    fn consecutive_empty_video_results_stop_the_batch() {
        let suspicious = CommentOutcome {
            primary_saved: 0,
            reply_saved: 0,
            expected_primary: None,
            failed_expands: 0,
            status: storage::STATUS_COMMENTS_PARTIAL,
            elapsed_seconds: 75.0,
            scroll_rounds: MAX_IDLE_SCROLL_ROUNDS,
            stop_reason: "idle_round_limit",
        };
        let healthy = CommentOutcome {
            primary_saved: 3,
            reply_saved: 0,
            expected_primary: Some(3),
            failed_expands: 0,
            status: storage::STATUS_COMMENTS_COMPLETE,
            elapsed_seconds: 10.0,
            scroll_rounds: 1,
            stop_reason: "api_has_more_false",
        };

        let mut breaker = EmptyResponseCircuitBreaker::default();
        assert!(breaker.observe("first", &suspicious).is_ok());
        assert!(breaker.observe("second", &suspicious).is_err());

        let mut reset_breaker = EmptyResponseCircuitBreaker::default();
        assert!(reset_breaker.observe("first", &suspicious).is_ok());
        assert!(reset_breaker.observe("healthy", &healthy).is_ok());
        assert!(reset_breaker.observe("after-reset", &suspicious).is_ok());
    }
}
