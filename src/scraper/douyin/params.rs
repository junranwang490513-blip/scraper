// 抖音 URL 常量、endpoint path 常量与 ID 归一化
// 硬规则：CDP 响应按 URL *path* 匹配（host 会在 www.douyin.com / www-hj.douyin.com 之间变化）

use std::sync::OnceLock;

use anyhow::{Context, bail};
use regex::Regex;
use serde_json::Value;

pub const DOUYIN_BASE_URL: &str = "https://www.douyin.com";

// ===== CDP 被动捕获的 endpoint path（按 path 匹配，不看 host）=====
pub const USER_PROFILE_PATH: &str = "/aweme/v1/web/user/profile/other/";
pub const USER_POST_PATH: &str = "/aweme/v1/web/aweme/post/";
pub const GENERAL_SEARCH_PATH: &str = "/aweme/v1/web/general/search/";
pub const VIDEO_SEARCH_PATH: &str = "/aweme/v1/web/search/item/";
pub const COMMENT_LIST_PATH: &str = "/aweme/v1/web/comment/list/";
pub const COMMENT_REPLY_PATH: &str = "/aweme/v1/web/comment/list/reply/";

/// 只有明确的 has_more=0/1 才能作为分页证据；异常响应不得伪装成正常到底。
pub fn explicit_has_more(body: &Value) -> anyhow::Result<bool> {
    if let Some(status) = body.get("status_code").and_then(Value::as_i64) {
        if status != 0 {
            bail!("Douyin response status_code={status}");
        }
    }
    let value = body
        .get("has_more")
        .and_then(Value::as_i64)
        .context("Douyin pagination response is missing numeric has_more")?;
    match value {
        0 => Ok(false),
        1 => Ok(true),
        other => bail!("Unexpected Douyin has_more value: {other}"),
    }
}

/// 用户主页 URL（流程 A 入口）
pub fn user_profile_url(sec_user_id: &str) -> String {
    format!("{DOUYIN_BASE_URL}/user/{sec_user_id}?from_tab_name=main")
}

/// 视频直达 URL（流程 C 入口）
pub fn video_url(aweme_id: &str) -> String {
    format!("{DOUYIN_BASE_URL}/video/{aweme_id}")
}

/// 判断 URL path 是否命中某个目标 endpoint。
/// 注意：一级评论 path 是二级评论 path 的前缀，调用方需先判断更长的 path。
pub fn url_path_matches(url: &str, endpoint_path: &str) -> bool {
    // 去掉 query 部分再匹配，避免 query 里出现 path 造成误判
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    without_query.contains(endpoint_path)
}

static AWEME_ID_PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();

/// 归一化 aweme_id，支持 5 种输入格式：
/// 纯数字 / /video/<id> URL / modal_id= / aweme_id= / item_id=（另兼容 vid=）
pub fn normalize_aweme_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Some(trimmed.to_string());
    }

    let patterns = AWEME_ID_PATTERNS.get_or_init(|| {
        [
            r"/video/(\d+)",
            r"/note/(\d+)",
            r"[?&]modal_id=(\d+)",
            r"[?&]aweme_id=(\d+)",
            r"[?&]item_id=(\d+)",
            r"[?&]vid=(\d+)",
        ]
        .iter()
        .map(|p| Regex::new(p).expect("static regex must compile"))
        .collect()
    });

    for re in patterns {
        if let Some(caps) = re.captures(trimmed) {
            return Some(caps[1].to_string());
        }
    }
    None
}

/// 从输入中提取 sec_user_id：支持主页 URL、sec_uid= query、或裸 ID 透传
pub fn normalize_sec_user_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    // URL 形式：/user/<sec_user_id> 或 sec_uid=<id>
    if trimmed.contains('/') || trimmed.contains('=') {
        for pat in [r"/user/([^/?#]+)", r"[?&]sec_uid=([^&#]+)"] {
            let re = Regex::new(pat).expect("static regex must compile");
            if let Some(caps) = re.captures(trimmed) {
                return Some(caps[1].to_string());
            }
        }
        return None;
    }
    // 裸 ID 直接透传
    Some(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_aweme_id_from_all_supported_formats() {
        // 纯数字
        assert_eq!(
            normalize_aweme_id("7657110996686867722").as_deref(),
            Some("7657110996686867722")
        );
        // 视频 URL
        assert_eq!(
            normalize_aweme_id("https://www.douyin.com/video/7657110996686867722").as_deref(),
            Some("7657110996686867722")
        );
        // modal_id（搜索页 modal 模式）
        assert_eq!(
            normalize_aweme_id(
                "https://www.douyin.com/search/kw?modal_id=7654514480117796130&type=video"
            )
            .as_deref(),
            Some("7654514480117796130")
        );
        // aweme_id / item_id query 参数
        assert_eq!(
            normalize_aweme_id("https://example.com/?aweme_id=123").as_deref(),
            Some("123")
        );
        assert_eq!(
            normalize_aweme_id("https://example.com/?x=1&item_id=456").as_deref(),
            Some("456")
        );
        // 无法识别
        assert_eq!(normalize_aweme_id("not-an-id"), None);
        assert_eq!(normalize_aweme_id(""), None);
    }

    #[test]
    fn normalizes_sec_user_id() {
        assert_eq!(
            normalize_sec_user_id(
                "https://www.douyin.com/user/MS4wLjABAAAAtest?from_tab_name=main"
            )
            .as_deref(),
            Some("MS4wLjABAAAAtest")
        );
        assert_eq!(
            normalize_sec_user_id("https://example.com/share?sec_uid=MS4wLjABAAAAxyz&foo=1")
                .as_deref(),
            Some("MS4wLjABAAAAxyz")
        );
        assert_eq!(
            normalize_sec_user_id("MS4wLjABAAAAtest").as_deref(),
            Some("MS4wLjABAAAAtest")
        );
        assert_eq!(normalize_sec_user_id(""), None);
    }

    #[test]
    fn url_path_matching_ignores_host_and_query() {
        // host 不同也能命中（www-hj）
        assert!(url_path_matches(
            "https://www-hj.douyin.com/aweme/v1/web/comment/list/?aweme_id=1&cursor=0",
            COMMENT_LIST_PATH
        ));
        // 二级评论 path 是一级的前缀扩展：更长的 path 要先匹配
        let reply_url = "https://www.douyin.com/aweme/v1/web/comment/list/reply/?item_id=1";
        assert!(url_path_matches(reply_url, COMMENT_REPLY_PATH));
        assert!(url_path_matches(reply_url, COMMENT_LIST_PATH)); // 前缀也会命中，调用方需先判断 reply
        // query 里藏 path 不误判
        assert!(!url_path_matches(
            "https://example.com/other?next=/aweme/v1/web/comment/list/",
            COMMENT_LIST_PATH
        ));
    }
}
