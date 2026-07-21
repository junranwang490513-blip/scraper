use crate::scraper::weibo::utils::{check_and_wait_for_user_action, is_logged_in};
use chaser_oxide::{Browser, ChaserPage};
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::sleep;

use crate::scraper::weibo::params::*;

#[allow(dead_code)]
pub async fn collect_post_ids(chaser: &ChaserPage) -> anyhow::Result<HashSet<(String, String)>> {
    let mut collected = HashSet::new();

    // JS to extract URLs based on user specified DOM path
    let posts_data: Option<Value> = chaser.evaluate(r#"
        Array.from(document.querySelectorAll('article')).map(article => {
            // Find element with class starting with '_body_'
            const body = Array.from(article.querySelectorAll('*')).find(el => el.className && typeof el.className === 'string' && el.className.startsWith('_body_'));
            if (!body) return null;
            
            // Find header tag
            const header = body.querySelector('header');
            if (!header) return null;
            
            // Find a tag with class starting with '_time_'
            const timeLink = Array.from(header.querySelectorAll('a')).find(el => el.className && typeof el.className === 'string' && el.className.startsWith('_time_'));
            if (!timeLink) return null;
            
            return timeLink.href;
        }).filter(url => url !== null)
    "#).await?;

    if let Some(Value::Array(urls)) = posts_data {
        for url_val in urls {
            if let Some(url) = url_val.as_str() {
                // Extract ID from URL
                // Format: https://weibo.com/[author_id]/[post_id]
                // We take the last segment
                if let Some(idx) = url.rfind('/') {
                    let post_id = &url[idx + 1..];
                    // remove any query params if present (though usually clean)
                    let post_id = post_id.split('?').next().unwrap_or(post_id);

                    if !post_id.is_empty() {
                        collected.insert((post_id.to_string(), url.to_string()));
                    }
                }
            }
        }
    }

    crate::logln!("Collected {} unique post IDs", collected.len());
    Ok(collected)
}

pub async fn task_scrape_by_author_id(
    _browser: &Browser,
    chaser: &ChaserPage,
    author_id: &str,
) -> anyhow::Result<()> {
    crate::logln!("Starting Weibo scrape for author: {}", author_id);

    // Validate author_id is numeric
    if !author_id.chars().all(char::is_numeric) {
        return Err(anyhow::anyhow!("Author ID must be numeric only"));
    }

    let target_url = format!("{}/{}", WEIBO_PROFILE_URL, author_id);

    crate::logln!("Navigating to: {}", target_url);

    // Initial navigation
    chaser.goto(&target_url).await?;

    // Wait for page load
    sleep(Duration::from_secs(5)).await;

    // Check login status and wait for user if needed
    // The requirement is: check_and_wait_for_user_action
    // This function will check login status and prompt user if not logged in
    let _ = check_and_wait_for_user_action(chaser, 5000).await?;

    // Double check login status before proceeding
    if !is_logged_in(chaser).await? {
        crate::logln!("Warning: Still not logged in after waiting. Scrape might fail.");
    } else {
        crate::logln!("Successfully logged in.");
    }

    // Scraper logic would go here (currently just navigation and login check as per request)
    crate::logln!(
        "Navigation and login check complete for author {}",
        author_id
    );

    Ok(())
}
