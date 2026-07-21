// 抖音任务核对报告：把本次观测数量与最终入库数量以 Markdown 留档。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::scraper::douyin::storage::RunDbStats;

pub fn write_keyword_report(
    task_id: &str,
    keyword: &str,
    observed_unique: usize,
    pagination_complete: bool,
    stop_reason: &str,
    db: &RunDbStats,
    run_status: &str,
    details: Option<&str>,
) -> anyhow::Result<PathBuf> {
    let directory = Path::new("reports/douyin");
    fs::create_dir_all(directory)?;
    let path = directory.join(format!("{task_id}.md"));
    let difference = db.total as i64 - observed_unique as i64;
    let status_lines = format_statuses(&db.statuses);
    let completeness = match stop_reason {
        "api_has_more_false" | "api_has_more_false+dom_end_marker" => {
            "API reported end of pagination"
        }
        "dom_end_marker" => "DOM displayed the end-of-results marker",
        "allowlist_complete" => "All requested allowlist videos were found",
        _ if pagination_complete => "Requested pagination scope completed",
        _ => "Stopped before a confirmed end; results may be incomplete",
    };
    let body = format!(
        "# Douyin scrape report\n\n\
         - Task ID: `{task_id}`\n\
         - Mode: keyword search\n\
         - Keyword: `{keyword}`\n\
         - Run status: `{run_status}`\n\
         - Finished at (UTC): `{}`\n\
         - Pagination: {completeness}\n\n\
         - Pagination stop reason: `{stop_reason}`\n\n\
         ## Count reconciliation\n\n\
         | Metric | Count |\n|---|---:|\n\
         | API-observed unique videos | {observed_unique} |\n\
         | Rows associated with this task in DB | {} |\n\
         | DB minus observed | {difference} |\n\n\
         The search endpoint does not expose a reliable total-result count. Therefore,\n\
         `API-observed unique videos` is the defensible expected count for this run, not\n\
         a claim about every video Douyin could theoretically return.\n\n\
         ## Database status distribution\n\n{status_lines}{}",
        chrono::Utc::now().format("%Y-%m-%d %H:%M:%S"),
        db.total,
        details.map_or_else(String::new, |value| format!("\n{value}\n")),
    );
    fs::write(&path, body)?;
    Ok(path)
}

pub fn write_run_report(
    task_id: &str,
    mode: &str,
    input: &str,
    observed: usize,
    run_status: &str,
    db: &RunDbStats,
    details: Option<&str>,
) -> anyhow::Result<PathBuf> {
    let directory = Path::new("reports/douyin");
    fs::create_dir_all(directory)?;
    let path = directory.join(format!("{task_id}.md"));
    let status_lines = format_statuses(&db.statuses);
    let body = format!(
        "# Douyin scrape report\n\n\
         - Task ID: `{task_id}`\n\
         - Mode: `{mode}`\n\
         - Input: `{input}`\n\
         - Run status: `{run_status}`\n\
         - Finished at (UTC): `{}`\n\n\
         ## Count reconciliation\n\n\
         | Metric | Count |\n|---|---:|\n\
         | Videos observed/requested | {observed} |\n\
         | Rows associated with this task in DB | {} |\n\n\
         ## Database status distribution\n\n{status_lines}{}",
        chrono::Utc::now().format("%Y-%m-%d %H:%M:%S"),
        db.total,
        details.map_or_else(String::new, |value| format!("\n{value}\n")),
    );
    fs::write(&path, body)?;
    Ok(path)
}

/// 区分“流程正常结束”与“每条评论均完整”，避免 COMPLETE 掩盖部分视频。
pub fn completion_status(
    pagination_complete: bool,
    comments_requested: bool,
    db: &RunDbStats,
) -> &'static str {
    if !pagination_complete {
        return "PARTIAL";
    }
    if comments_requested
        && db
            .statuses
            .keys()
            .any(|status| status == "COMMENTS_PARTIAL" || status == "ERROR")
    {
        "COMPLETE_WITH_PARTIALS"
    } else {
        "COMPLETE"
    }
}

fn format_statuses(statuses: &BTreeMap<String, i64>) -> String {
    if statuses.is_empty() {
        return "- No rows associated with this task.\n".to_string();
    }
    statuses
        .iter()
        .map(|(status, count)| format!("- `{status}`: {count}\n"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_distinguishes_execution_from_comment_completeness() {
        let mut db = RunDbStats::default();
        db.statuses.insert("COMMENTS_COMPLETE".to_string(), 10);
        db.statuses.insert("COMMENTS_PARTIAL".to_string(), 1);
        assert_eq!(completion_status(true, true, &db), "COMPLETE_WITH_PARTIALS");
        assert_eq!(completion_status(true, false, &db), "COMPLETE");
        assert_eq!(completion_status(false, true, &db), "PARTIAL");
    }
}
