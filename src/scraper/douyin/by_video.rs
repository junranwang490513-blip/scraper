// 流程 D：指定单个或批量视频，直接进入评论采集；不再借关键词搜索绕路。

use std::collections::HashSet;

use anyhow::{Context, bail};
use chaser_oxide::{Browser, ChaserPage};

use crate::config::get_config;
use crate::logln;
use crate::scraper::douyin::storage::{self, DbHandles, now_timestamp};
use crate::scraper::douyin::{comments, pacing, params, report};

const UNKNOWN_AUTHOR: &str = "UNKNOWN";

pub async fn task_scrape_by_video(
    _browser: &Browser,
    chaser: &ChaserPage,
    explicit_inputs: Vec<String>,
    source_task_id: Option<String>,
    skip_partial: bool,
    task_id: Option<String>,
) -> anyhow::Result<()> {
    let config = get_config();
    let mut db = DbHandles::from_config(&config)?;

    let mut inputs = explicit_inputs;
    if let Some(source) = source_task_id.as_deref() {
        let saved = db.video_ids_for_run(source, !skip_partial)?;
        if saved.is_empty() && inputs.is_empty() {
            bail!("No videos found for source task '{source}'");
        }
        logln!(
            "Loaded {} videos from source task {source} (skip_partial={skip_partial})",
            saved.len()
        );
        inputs.extend(saved);
    }

    let mut seen = HashSet::new();
    let videos: Vec<String> = inputs
        .iter()
        .filter_map(|input| params::normalize_aweme_id(input))
        .filter(|id| seen.insert(id.clone()))
        .collect();
    if videos.is_empty() {
        bail!("by_video contains no valid Douyin video IDs or URLs");
    }

    let input_label = source_task_id
        .as_deref()
        .map(|source| format!("source_task:{source};skip_partial={skip_partial}"))
        .unwrap_or_else(|| format!("{} explicit videos", videos.len()));
    if let Some(task_id) = task_id.as_deref() {
        db.start_run(task_id, "by_video", &input_label, &now_timestamp())?;
    }

    // 评论表有视频外键；直达视频前先创建可追踪占位行。
    let now = now_timestamp();
    for aweme_id in &videos {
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

    let mut comment_rows = Vec::new();
    let collection_result: anyhow::Result<()> = async {
        let mut empty_response_breaker = comments::EmptyResponseCircuitBreaker::default();
        for (index, aweme_id) in videos.iter().enumerate() {
            logln!(
                "[{}/{}] Collecting comments for video {aweme_id}",
                index + 1,
                videos.len()
            );
            let outcome = match comments::task_collect_comments(chaser, &mut db, aweme_id).await {
                Ok(outcome) => outcome,
                Err(error) => {
                    // 长任务中途失败时保留真实进度，避免视频仍显示为尚未开始的 ID_ONLY。
                    let saved = db.count_comments(aweme_id)?;
                    let status = if saved > 0 {
                        storage::STATUS_COMMENTS_PARTIAL
                    } else {
                        storage::STATUS_ERROR
                    };
                    db.update_video_status(aweme_id, status, &now_timestamp())?;
                    return Err(error).with_context(|| {
                        format!("Comment collection failed for video {aweme_id}")
                    });
                }
            };
            logln!(
                "Video {aweme_id}: {} primary + {} reply comments, status={}, elapsed={:.1}s",
                outcome.primary_saved,
                outcome.reply_saved,
                outcome.status,
                outcome.elapsed_seconds
            );
            empty_response_breaker.observe(aweme_id, &outcome)?;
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
            if index + 1 < videos.len() {
                pacing::between_videos().await;
            }
        }
        Ok(())
    }
    .await;

    if let Err(error) = collection_result {
        if let Some(task_id) = task_id.as_deref() {
            let stats = db.video_run_stats(task_id)?;
            db.finish_run(
                task_id,
                "FAILED",
                videos.len() as i64,
                stats.total,
                &now_timestamp(),
            )?;
            let path = report::write_run_report(
                task_id,
                "by_video",
                &input_label,
                videos.len(),
                "FAILED",
                &stats,
                None,
            )?;
            logln!("Failed run report: {}", path.display());
        }
        return Err(error);
    }

    if let Some(task_id) = task_id.as_deref() {
        let stats = db.video_run_stats(task_id)?;
        let run_status = report::completion_status(true, true, &stats);
        let details = format!(
            "## Comment pagination evidence\n\n\
             Counts below are from this execution; the database may retain additional comments from earlier reruns.\n\n\
             | Video | API primary total | Primary saved | Replies saved | Failed expands | Scroll rounds | Stop reason | Seconds |\n\
             |---|---:|---:|---:|---:|---:|---|---:|\n{}",
            comment_rows.join("\n")
        );
        db.finish_run(
            task_id,
            run_status,
            videos.len() as i64,
            stats.total,
            &now_timestamp(),
        )?;
        let path = report::write_run_report(
            task_id,
            "by_video",
            &input_label,
            videos.len(),
            run_status,
            &stats,
            Some(&details),
        )?;
        logln!("Run report: {}", path.display());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_deduplicates_video_inputs() {
        let inputs = [
            "123",
            "https://www.douyin.com/video/123",
            "https://www.douyin.com/video/456",
            "invalid",
        ];
        let mut seen = HashSet::new();
        let videos: Vec<_> = inputs
            .iter()
            .filter_map(|input| params::normalize_aweme_id(input))
            .filter(|id| seen.insert(id.clone()))
            .collect();
        assert_eq!(videos, ["123", "456"]);
    }
}
