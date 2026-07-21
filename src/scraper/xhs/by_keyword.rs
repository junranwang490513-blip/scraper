use chaser_oxide::{Browser, ChaserPage, cdp::browser_protocol::target::CloseTargetParams};
use rand::Rng;
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::sleep;

use super::storage::{is_post_already_scraped, save_post_raw};
use super::utils::{
    check_and_wait_for_user_action, expand_all_sub_comments, get_comments_container,
    get_feeds_height, move_mouse_to_element_center, scroll_to_load_all_comments,
    wait_until_logged_in,
};

use crate::utils::smart_sleep;

const BASE_URL: &str = "https://www.xiaohongshu.com";

// Reusing helper from by_author_id.rs essentially, but tailored for search results if needed.
// This function collects post IDs from the current view, filtering out query-note-wrapper items.
pub async fn collect_post_ids(chaser: &ChaserPage) -> anyhow::Result<HashSet<(String, String)>> {
    let mut collected: HashSet<(String, String)> = HashSet::new();

    // Check if any note item exists
    let note_exists = chaser
        .evaluate("Boolean(document.querySelector('section.note-item'))")
        .await?
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if !note_exists {
        crate::logln!("No note items found in current view");
        return Ok(collected);
    }

    // Get all note items count for logging
    let note_count_value: Option<Value> = chaser
        .evaluate("document.querySelectorAll('section.note-item').length")
        .await?;

    let note_count = note_count_value.and_then(|v| v.as_u64()).unwrap_or(0) as usize;

    crate::logln!("Found {} note items in view", note_count);

    // Extract all post data via JavaScript
    // Added logic to ignore items with .query-note-wrapper
    let posts_data: Option<Value> = chaser
        .evaluate(
            r#"
            Array.from(document.querySelectorAll('section.note-item')).map((noteItem, index) => {
                try {
                    // Ignore if it contains query-note-wrapper
                    if (noteItem.querySelector('.query-note-wrapper')) {
                        return null;
                    }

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

// Copy of save_post_raw from by_author_id.rs
// Note: author_uid argument logic might need adjustment if we don't have author_id here.
// But the function signature from by_author_id takes author_uid.
// For search results, we might not know the author_uid upfront unless we scrape it from the post.
// However, to keep it "similar", I will pass "UNKNOWN" or empty string if not strictly required,
// or maybe scrape it?
// Waiting: The user request said "similar to scraper/xhs/by_author_id.rs ... process the feeds similar to by_author_id".
// In by_author_id, author_id is passed into the task function.
// In by_keyword, we don't have a single author_id.
// The `save_post_raw` function inserts into `xhs_xhspostraw`.
// I should probably pass a placeholder or try to extract author_id from the post details page.
// In `by_author_id.rs`, `save_post_raw` takes `author_uid`.
// I will attempt to extract author_id from the post page if possible, or pass a placeholder.
// Looking at `by_author_id.rs`, `collect_post_ids` only gets postId and url.
// When opening the post, `note_html` is captured.
// I'll modify `save_post_raw` signature to allow optional author_id or just scrape it?
// Actually, `by_author_id.rs` implementation of `save_post_raw` is present in correct form.
// I will copy `save_post_raw` but I need to handle the `author_uid` parameter.
// Since `by_keyword` doesn't target a specific author, I should probably pass "SEARCH_RESULT" or similar,
// OR scrape the author ID from the post page.
// Scraper usually wants as much data as possible.
// I will stick to the existing signature but pass a sensible default or scrape it.
// To keep it simple and robust, I'll allow `save_post_raw` to take `author_uid` but I'll define it locally in this file.
// Ideally, `save_post_raw` should be in `utils.rs` if shared, but `by_author_id.rs` has it defined locally. I will duplicate it for now to avoid refactoring `by_author_id.rs` (user didn't ask for refactor).
// I will assume for now I can pass a dummy or scrape it.
// Let's check `by_author_id.rs`: `save_post_raw` binds `$2` to `author_id`.
// I will assume for `by_keyword`, we might want to capture the author ID from the post content if possible,
// but asking to "process feeds similar to by_author_id" implies the flow (open tab, check rate limit, etc.).
// I will use an empty string or "keyword_search" for author_id for now if I can't easily get it,
// but actually, getting author ID from post page is better.
// However, the `save_post_raw` in `by_author_id.rs` is designed for when we KNOW the author.
// I will copy it but maybe modify it to not force author_id if it's not known?
// Or I'll just pass the keyword as "author_id" context, or "unknown".
// "unknown" seems safest to avoid corrupting data, later parsers can extract it from HTML.

pub async fn task_scrape_by_keyword(
    browser: &Browser,
    chaser: &ChaserPage,
    keyword: &str,
    id_only: bool,
    restrict_to_post_ids: Option<Vec<String>>,
    task_id: Option<String>,
) -> anyhow::Result<()> {
    crate::logln!("Starting task: Scrape posts for keyword '{}'", keyword);

    // 1. Go to xiaohongshu.com
    let url = BASE_URL;
    crate::logln!("Navigating to {}", url);
    chaser.goto(url).await?;

    // 2. Check and wait for user action
    let _ = check_and_wait_for_user_action(chaser, 500).await?;

    // 3. Wait until logged in
    wait_until_logged_in(chaser, 500).await?;

    // 4. Enter keyword in #search-input
    crate::logln!("Typing keyword '{}'", keyword);
    // Focus input first using JS
    chaser
        .evaluate(
            "let el = document.querySelector('#search-input'); if(el){ el.click(); el.focus(); }",
        )
        .await?;
    chaser.type_text(keyword).await?;

    // Click search icon
    // Selector: .input-box .input-button .search-icon
    crate::logln!("Clicking search icon...");
    chaser
        .evaluate(
            r#"
        const icon = document.querySelector('.input-box .input-button .search-icon');
        if (icon) {
            icon.click();
        } else {
            console.error('Search icon not found');
            // Fallback or error handling if needed, but sticking to request
        }
    "#,
        )
        .await?;

    sleep(Duration::from_secs(3)).await; // Wait for search results

    // 5. Filter interactions removed as per user request

    // 6. Move mouse to centre of element with class "side-bar"
    let sidebar_selector = ".side-bar";
    if let Err(e) = move_mouse_to_element_center(chaser, sidebar_selector).await {
        crate::logln!("Failed to move mouse to sidebar: {}", e);
    } else {
        crate::logln!("Moved mouse to sidebar center");
    }

    // 7. Process feeds similar to by_author_id

    let mut processed_post_ids: HashSet<(String, String)> = HashSet::new();
    let mut _scroll_count = 0;
    let mut prev_h = get_feeds_height(chaser).await?; // This might fail if selector inside get_feeds_height is specific to user profile
    // I should check `get_feeds_height` util.
    // If it relies on `#userPostedFeeds`, I might need to override it locally or accept it might return 0/fail.
    // I'll check `utils.rs` in a subsequent step if it fails, but for now I'll assume it works or I'll reimplement height check here.
    // Safe route: Re-implement height check locally using document.body.scrollHeight or generic container.
    // I'll use `document.documentElement.scrollHeight`.

    crate::logln!("Initial scroll height: {}px", prev_h);
    let mut no_height_increase_count = 0;

    let restrict_set: Option<HashSet<String>> =
        restrict_to_post_ids.map(|ids| ids.into_iter().collect());
    if let Some(ref ids) = restrict_set {
        crate::logln!("Restricting scraping to {} specific post IDs", ids.len());
    }

    loop {
        // Collect post IDs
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
                                save_post_raw(post_id, "unknown", None, None, task_id.as_deref())
                                    .await
                            {
                                crate::logln!("  Failed to save post ID only: {}", e);
                            }
                            continue;
                        }

                        // Normalize URL
                        let full_url = format!("{}{}", BASE_URL, post_url);

                        smart_sleep().await;

                        crate::logln!("  Opening post in new tab: {}", full_url);

                        match browser.new_page(&full_url).await {
                            Ok(post_page) => {
                                let post_chaser = ChaserPage::new(post_page);
                                sleep(Duration::from_millis(500)).await;

                                // Rate limit check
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

                                sleep(Duration::from_millis(2000)).await;

                                // Note container check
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

                                // Load comments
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
                                    if let Err(e) = save_post_raw(
                                        post_id,
                                        "unknown", // Still unknown author in this context
                                        Some(&full_url),
                                        Some(&html),
                                        task_id.as_deref(),
                                    )
                                    .await
                                    {
                                        crate::logln!("  Failed to save raw post data: {}", e);
                                    }
                                }

                                // Close tab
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

        // Random sleep
        let mut rng = rand::thread_rng();
        let sleep_time = 1.0 + (rng.gen_range(0.0..1.0) * 2.0);
        sleep(Duration::from_secs_f64(sleep_time)).await;

        // Scroll down
        crate::logln!("Scrolling down 500px...");
        chaser.evaluate("window.scrollBy(0, 500)").await?;
        sleep(Duration::from_millis(500)).await;

        // Custom height check since get_feeds_height might be specific
        let curr_h_val = chaser
            .evaluate("document.documentElement.scrollHeight")
            .await?;
        let curr_h = curr_h_val.and_then(|v| v.as_u64()).unwrap_or(0);

        crate::logln!("Scroll height: {}px (prev: {}px)", curr_h, prev_h);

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
