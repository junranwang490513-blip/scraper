use chaser_oxide::{Browser, ChaserPage, cdp::browser_protocol::target::CloseTargetParams};
use rand::Rng;
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::sleep;

use super::storage::{is_post_already_scraped, save_post_raw};
use super::utils::{
    check_and_wait_for_user_action, expand_all_sub_comments, get_comments_container,
    get_feeds_height, scroll_to_load_all_comments, wait_for_feeds_loading_indicator,
    wait_until_logged_in,
};

use crate::utils::smart_sleep;

const BASE_URL: &str = "https://www.xiaohongshu.com";
const USER_PROFILE_URL: &str = "https://www.xiaohongshu.com/user/profile";

pub async fn collect_post_ids(chaser: &ChaserPage) -> anyhow::Result<HashSet<(String, String)>> {
    let mut collected: HashSet<(String, String)> = HashSet::new();

    // Check if feed container exists
    let feed_exists = chaser
        .evaluate("Boolean(document.querySelector('#userPostedFeeds'))")
        .await?
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if !feed_exists {
        crate::logln!("userPostedFeeds container not found");
        return Ok(collected);
    }

    // Get all note items in feed
    let note_count_value: Option<Value> = chaser
        .evaluate("document.querySelectorAll('#userPostedFeeds section.note-item').length")
        .await?;

    let note_count = note_count_value.and_then(|v| v.as_u64()).unwrap_or(0) as usize;

    crate::logln!("Found {} note items in feed", note_count);

    // Extract all post data in one go via JavaScript
    let posts_data: Option<Value> = chaser
        .evaluate(
            r#"
            Array.from(document.querySelectorAll('#userPostedFeeds section.note-item')).map((noteItem, index) => {
                try {
                    const anchors = noteItem.querySelectorAll('a');
                    if (anchors.length < 2) return null;

                    const hiddenHref = anchors[0].getAttribute('href');
                    const visibleHref = anchors[1].getAttribute('href');

                    if (!hiddenHref || !hiddenHref.startsWith('/explore/')) return null;

                    const match = hiddenHref.match(/^\/explore\/([A-Za-z0-9_-]+)/);
                    if (!match) return null;

                    const postId = match[1];
                    return { postId, url: visibleHref };
                } catch (e) {
                    console.log('Error parsing note-item ' + index + ': ' + e);
                    return null;
                }
            }).filter(x => x !== null)
            "#,
        )
        .await?;

    if let Some(Value::Array(posts)) = posts_data {
        for post in posts {
            if let (Some(post_id), Some(url)) = (
                post.get("postId").and_then(|v| v.as_str()),
                post.get("url").and_then(|v| v.as_str()),
            ) {
                collected.insert((post_id.to_string(), url.to_string()));
            }
        }
    }

    crate::logln!("Collected {} post IDs", collected.len());
    Ok(collected)
}

// post_already_scraped moved to storage.rs as is_post_already_scraped

pub async fn task_scrape_all_posts(
    browser: &Browser,
    chaser: &ChaserPage,
    author_id: &str,
    id_only: bool,
    restrict_to_post_ids: Option<Vec<String>>,
    task_id: Option<String>,
) -> anyhow::Result<()> {
    crate::logln!("Starting task: Scrape posts for provided author");

    let url = format!("{}/{}", USER_PROFILE_URL, author_id);
    crate::logln!("Navigating to {}", url);
    chaser.goto(&url).await?;

    // Check for login/captcha
    let _ = check_and_wait_for_user_action(chaser, 500).await?;

    // Verify logged in - loop until logged in
    wait_until_logged_in(chaser, 500).await?;

    let mut processed_post_ids: HashSet<(String, String)> = HashSet::new();
    let mut _scroll_count = 0;
    let mut prev_h = get_feeds_height(chaser).await?;
    crate::logln!("Initial feed height: {}px", prev_h);
    let mut no_height_increase_count = 0;

    // Convert restrict list to HashSet for fast lookup
    let restrict_set: Option<HashSet<String>> =
        restrict_to_post_ids.map(|ids| ids.into_iter().collect());
    if let Some(ref ids) = restrict_set {
        crate::logln!("Restricting scraping to {} specific post IDs", ids.len());
    }

    loop {
        // Collect post IDs from current view
        crate::logln!("Getting post IDs from current view...");
        let post_ids = collect_post_ids(chaser).await?;
        crate::logln!("Found: {} posts", post_ids.len());

        if !post_ids.is_empty() {
            let new_post_ids: Vec<_> = post_ids.difference(&processed_post_ids).cloned().collect();

            if new_post_ids.is_empty() {
                crate::logln!("No new posts to process");
            } else {
                crate::logln!("Found {} new posts to process", new_post_ids.len());

                let (mut to_process, skipped_for_restrict): (
                    Vec<(String, String)>,
                    Vec<(String, String)>,
                ) = if let Some(ref restrict_set) = restrict_set {
                    let (in_restrict, not_in_restrict): (Vec<_>, Vec<_>) = new_post_ids
                        .into_iter()
                        .partition(|(post_id, _)| restrict_set.contains(post_id));
                    (in_restrict, not_in_restrict)
                } else {
                    (new_post_ids, Vec::new())
                };

                if !skipped_for_restrict.is_empty() {
                    crate::logln!(
                        "Skipping {} posts (not in restrict list)",
                        skipped_for_restrict.len()
                    );
                    processed_post_ids.extend(skipped_for_restrict);
                }

                if to_process.is_empty() {
                    crate::logln!("No new posts to process after restrict filter");
                } else {
                    let mut not_scraped: Vec<(String, String)> = Vec::new();

                    for (post_id, post_url) in to_process.drain(..) {
                        match is_post_already_scraped(&post_id).await {
                            Ok(true) => {
                                crate::logln!(
                                    "  Post {} already scraped with HTML content, skipping",
                                    post_id
                                );
                                processed_post_ids.insert((post_id, post_url));
                            }
                            Err(e) => {
                                crate::logln!(
                                    "  Failed to check if post {} exists: {}",
                                    post_id,
                                    e
                                );
                                not_scraped.push((post_id, post_url));
                            }
                            Ok(false) => {
                                not_scraped.push((post_id, post_url));
                            }
                        }
                    }

                    // Process each non-scraped post
                    for (post_id, post_url) in &not_scraped {
                        crate::logln!("Processing post {}", post_id);

                        // If id_only mode, just save the post ID and continue
                        if id_only {
                            if let Err(e) =
                                save_post_raw(post_id, author_id, None, None, task_id.as_deref())
                                    .await
                            {
                                crate::logln!("  Failed to save post ID only: {}", e);
                            }
                            continue;
                        }

                        // Normalize URL
                        let full_url = format!("{}{}", BASE_URL, post_url);

                        // Two-layer smart sleep before opening post
                        smart_sleep().await;

                        // Open post in new tab
                        crate::logln!("  Opening post in new tab: {}", full_url);

                        match browser.new_page(&full_url).await {
                            Ok(post_page) => {
                                let post_chaser = ChaserPage::new(post_page);
                                sleep(Duration::from_millis(500)).await;

                                // Check for rate limiting
                                let rate_limited = post_chaser
                                    .evaluate(
                                        "Boolean(document.body.textContent.includes('访问频次异常'))",
                                    )
                                    .await
                                    .ok()
                                    .and_then(|v| v.and_then(|val| val.as_bool()))
                                    .unwrap_or(false);

                                if rate_limited {
                                    crate::logln!("  Rate limit detected, skipping post");
                                    continue;
                                }

                                // Wait for note container
                                sleep(Duration::from_millis(2000)).await;

                                // Check if note container exists
                                let note_exists = post_chaser
                                    .evaluate("Boolean(document.querySelector('#noteContainer'))")
                                    .await
                                    .ok()
                                    .and_then(|v| v.and_then(|val| val.as_bool()))
                                    .unwrap_or(false);

                                if !note_exists {
                                    crate::logln!("  #noteContainer not found for {}", post_id);
                                    continue;
                                }

                                // Get comments container and scroll to load all comments
                                crate::logln!("  Loading comments...");
                                if let Ok(has_comments) = get_comments_container(&post_chaser).await
                                {
                                    if has_comments {
                                        let _ = scroll_to_load_all_comments(&post_chaser).await;
                                        let _ = expand_all_sub_comments(&post_chaser).await;
                                        crate::logln!("  Comments loaded");
                                    } else {
                                        crate::logln!("  No comments container found");
                                    }
                                }

                                // Get note HTML
                                let note_html: Option<String> = post_chaser
                                    .evaluate("document.querySelector('#noteContainer')?.innerHTML")
                                    .await
                                    .ok()
                                    .and_then(|v| {
                                        v.and_then(|val| val.as_str().map(|s| s.to_string()))
                                    });

                                if let Some(html) = note_html {
                                    crate::logln!("  Captured note HTML ({} bytes)", html.len());
                                    // Save note HTML to xhs_posts_raw table
                                    if let Err(e) = save_post_raw(
                                        post_id,
                                        author_id,
                                        Some(&full_url),
                                        Some(&html),
                                        task_id.as_deref(),
                                    )
                                    .await
                                    {
                                        crate::logln!("  Failed to save raw post data: {}", e);
                                    }
                                }

                                // Close the post tab by dropping the ChaserPage
                                let target_id = post_chaser.raw_page().target_id().clone();

                                let params = CloseTargetParams::builder()
                                    .target_id(target_id)
                                    .build()
                                    .map_err(anyhow::Error::msg)?;

                                post_chaser.raw_page().execute(params).await?;
                                crate::logln!("  Closed post tab");
                            }
                            Err(e) => {
                                crate::logln!("  Failed to open post {}: {}", post_id, e);
                                continue;
                            }
                        }
                    }

                    processed_post_ids.extend(not_scraped);
                }
            }
        }

        // Random sleep between scrolls (1-3 seconds)
        let mut rng = rand::thread_rng();
        let sleep_time = 1.0 + (rng.gen_range(0.0..1.0) * 2.0);
        sleep(Duration::from_secs_f64(sleep_time)).await;

        // Scroll down
        crate::logln!("Scrolling down 500px...");
        chaser.evaluate("window.scrollBy(0, 500)").await?;

        // Wait for content to load
        sleep(Duration::from_millis(500)).await;

        // Check for loading indicator
        let _ = wait_for_feeds_loading_indicator(chaser).await;

        _scroll_count += 1;

        // Check if feed height increased
        let curr_h = get_feeds_height(chaser).await?;
        crate::logln!("Feed height: {}px (prev: {}px)", curr_h, prev_h);

        if curr_h <= prev_h {
            no_height_increase_count += 1;
            crate::logln!("No height increase ({}/5)", no_height_increase_count);

            if no_height_increase_count >= 5 {
                crate::logln!("No height increase after 5 scrolls. Reached the end.");
                break;
            }
        } else {
            no_height_increase_count = 0;
            prev_h = curr_h;
        }
    }

    crate::logln!("Total posts processed: {}", processed_post_ids.len());
    Ok(())
}
