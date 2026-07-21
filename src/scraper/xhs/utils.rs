use chaser_oxide::ChaserPage;
use serde_json::Value;
use std::time::Duration;
use tokio::time::sleep;

pub async fn is_logged_in(chaser: &ChaserPage) -> anyhow::Result<bool> {
    // Use a light DOM query to check for the user sidebar element.
    let sidebar_exists: Option<Value> = chaser
        .evaluate("Boolean(document.querySelector('.user.side-bar-component'))")
        .await?;

    let logged_in = sidebar_exists.and_then(|v| v.as_bool()).unwrap_or(false);

    if logged_in {
        crate::utils::log::log_line("User sidebar component found - already logged in!");
    } else {
        crate::utils::log::log_line("User sidebar component not found - not logged in");
    }

    Ok(logged_in)
}

pub async fn check_and_wait_for_user_action(
    chaser: &ChaserPage,
    timeout_ms: u64,
) -> anyhow::Result<bool> {
    sleep(Duration::from_millis(timeout_ms)).await;

    let login_required = chaser
        .evaluate("Boolean(document.querySelector('#login-btn'))")
        .await?
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let captcha_required = chaser
        .evaluate("Boolean(document.querySelector('#red-captcha'))")
        .await?
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if login_required || captcha_required {
        if login_required {
            crate::utils::log::log_line("Login button detected. Please log in...");
        }
        if captcha_required {
            crate::utils::log::log_line(
                "Captcha detected (red-captcha). Please complete the captcha...",
            );
        }

        crate::utils::log::log_line("Press Enter after you have completed the required steps...");
        let mut buffer = String::new();
        let _ = std::io::stdin().read_line(&mut buffer);
        crate::utils::log::log_line("Continuing...");
        return Ok(true);
    }

    Ok(false)
}

pub async fn wait_until_logged_in(chaser: &ChaserPage, timeout_ms: u64) -> anyhow::Result<()> {
    loop {
        let logged_in = is_logged_in(chaser).await?;
        if logged_in {
            break;
        }

        let _ = check_and_wait_for_user_action(chaser, timeout_ms).await?;
    }
    Ok(())
}

#[allow(dead_code)]
pub async fn should_skip_comments(chaser: &ChaserPage, num_comments: u32) -> anyhow::Result<bool> {
    let mut no_comments_flag = false;

    // Check if num_comments is 0
    if num_comments == 0 {
        no_comments_flag = true;
    } else {
        // Check if .no-comments element exists on the page
        let no_comments_exists = chaser
            .evaluate("Boolean(document.querySelector('.no-comments'))")
            .await?
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if no_comments_exists {
            no_comments_flag = true;
        }
    }

    if no_comments_flag {
        crate::utils::log::log_line(
            "  (Info) No comments to process (num_comments=0 or .no-comments present). Skipping comment extraction.",
        );
    }

    Ok(no_comments_flag)
}

pub async fn get_feeds_height(chaser: &ChaserPage) -> anyhow::Result<u64> {
    let height: Option<Value> = chaser
        .evaluate("parseInt(document.querySelector('#userPostedFeeds')?.style.height || '0')")
        .await?;

    Ok(height.and_then(|v| v.as_u64()).unwrap_or(0))
}

pub async fn wait_for_feeds_loading_indicator(chaser: &ChaserPage) -> anyhow::Result<()> {
    // Check if loading indicator exists and wait for it to disappear
    let max_waits = 10;
    for _ in 0..max_waits {
        let is_loading = chaser
            .evaluate("Boolean(document.querySelector('.feeds-loading-indicator, .loading, [class*=\"loading\"]'))")
            .await?
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if !is_loading {
            break;
        }
        sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

pub async fn get_comments_container(chaser: &ChaserPage) -> anyhow::Result<bool> {
    // First try to wait for comments container to appear (2.5 seconds)
    let container_exists = chaser
        .evaluate("Boolean(document.querySelector('.comments-container'))")
        .await?
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if container_exists {
        return Ok(true);
    }

    // If not found, try scrolling and checking up to 6 times
    for _ in 0..6 {
        // Scroll down 1500px using mouse wheel
        let _ = chaser.evaluate("window.scrollBy(0, 1500)").await;

        // Wait 400ms
        sleep(Duration::from_millis(400)).await;

        // Check if comments container appeared
        let container_exists = chaser
            .evaluate("Boolean(document.querySelector('.comments-container'))")
            .await?
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if container_exists {
            return Ok(true);
        }
    }

    Ok(false)
}

pub async fn scroll_to_load_all_comments(chaser: &ChaserPage) -> anyhow::Result<()> {
    let mut total_parent_comments_count = 0u64;
    let mut no_change_in_parent_comments_count = 0;

    loop {
        // Check if .end-container is present (indicates end of comments)
        let end_container_count: Option<Value> = chaser
            .evaluate("document.querySelectorAll('.comments-container .end-container').length")
            .await?;

        let has_end_container = end_container_count.and_then(|v| v.as_u64()).unwrap_or(0) > 0;

        if has_end_container {
            crate::utils::log::log_line("    End of comments reached");
            break;
        }

        // Count current parent comments
        let current_parent_comments_count: Option<Value> = chaser
            .evaluate("document.querySelectorAll('.comments-container .parent-comment').length")
            .await?;

        let current_count = current_parent_comments_count
            .and_then(|v| v.as_u64())
            .unwrap_or(0);

        // Check if comment count increased
        if current_count > total_parent_comments_count {
            total_parent_comments_count = current_count;
            no_change_in_parent_comments_count = 0;
            crate::utils::log::log_line(format!("    Found {} parent comments", current_count));
        } else {
            no_change_in_parent_comments_count += 1;
        }

        // If no change for 5 iterations, stop trying
        if no_change_in_parent_comments_count >= 5 {
            crate::utils::log::log_line("    No new comments loaded after 5 attempts");
            break;
        }
        // use move_mouse_to_element_center to replace the above scrolling
        let _ = move_mouse_to_element_center(chaser, ".interaction-container").await;
        // then use async fn scroll_human(&self, delta_y: i32) -> Result<()>; to scroll down 500px
        let _ = chaser.scroll_human(500).await;
        // Wait before scrolling again
        sleep(Duration::from_millis(500)).await;
    }

    Ok(())
}

/// Move the mouse to the center of an element on the page.
///
/// # Arguments
/// * `chaser` - The ChaserPage instance
/// * `selector` - CSS selector for the target element
///
/// # Returns
/// Returns Ok(()) if successful, or an error if the element is not found or positioning fails.
pub async fn move_mouse_to_element_center(
    chaser: &ChaserPage,
    selector: &str,
) -> anyhow::Result<()> {
    let script = format!(
        r#"(() => {{
            const element = document.querySelector('{}');
            if (!element) {{
                return null;
            }}
            const rect = element.getBoundingClientRect();
            return {{
                x: rect.left + rect.width / 2,
                y: rect.top + rect.height / 2
            }};
        }})()"#,
        selector.replace('\\', "\\\\").replace('\'', "\\'")
    );

    let position: Option<Value> = chaser.evaluate(&script).await?;

    match position {
        Some(pos) => {
            let x = pos["x"]
                .as_f64()
                .ok_or_else(|| anyhow::anyhow!("Failed to get x coordinate"))?;
            let y = pos["y"]
                .as_f64()
                .ok_or_else(|| anyhow::anyhow!("Failed to get y coordinate"))?;

            // Move mouse to the calculated center position
            chaser.move_mouse_human(x, y).await?;

            Ok(())
        }
        None => Err(anyhow::anyhow!("Element not found: {}", selector)),
    }
}

pub async fn expand_all_sub_comments(chaser: &ChaserPage) -> anyhow::Result<()> {
    // Get all parent comments
    let pc_count: Option<Value> = chaser
        .evaluate("document.querySelectorAll('.comments-container .parent-comment').length")
        .await?;

    let parent_comment_count = pc_count.and_then(|v| v.as_u64()).unwrap_or(0) as usize;

    crate::utils::log::log_line(format!(
        "    Found {} top-level comments",
        parent_comment_count
    ));

    // Process each parent comment
    for ci in 0..parent_comment_count {
        // Expand all .show-more buttons in the reply container
        loop {
            // Check if there's a .show-more button in this parent comment's reply container
            let show_more_exists: Option<Value> = chaser
                .evaluate(&format!(
                    "(() => {{
                        const parentComments = document.querySelectorAll('.comments-container .parent-comment');
                        const pc = parentComments[{}];
                        const replyContainer = pc?.querySelector('.reply-container');
                        const showMore = replyContainer?.querySelector('.show-more');
                        return Boolean(showMore);
                    }})()",
                    ci
                ))
                .await?;

            let has_show_more = show_more_exists.and_then(|v| v.as_bool()).unwrap_or(false);

            if !has_show_more {
                break;
            }

            // Scroll into view and click the .show-more button
            let _ = chaser.evaluate(&format!(
                "(() => {{
                    const parentComments = document.querySelectorAll('.comments-container .parent-comment');
                    const pc = parentComments[{}];
                    const replyContainer = pc?.querySelector('.reply-container');
                    const showMore = replyContainer?.querySelector('.show-more');
                    if (showMore) {{
                        showMore.scrollIntoView({{ behavior: 'smooth', block: 'center' }});
                        showMore.click();
                    }}
                }})()",
                ci
            )).await;

            // Wait for content to load
            sleep(Duration::from_millis(400)).await;
        }
    }

    Ok(())
}

#[allow(dead_code)]
pub async fn move_mouse_vertical(
    chaser: &ChaserPage,
    ref_selector: &str,
    target_selector: &str,
) -> anyhow::Result<()> {
    // Escape standard JS characters for selectors
    let script = format!(
        r#"(() => {{
            const refEl = document.querySelector('{}');
            const targetEl = document.querySelector('{}');
            if (!refEl || !targetEl) return null;
            const refRect = refEl.getBoundingClientRect();
            const targetRect = targetEl.getBoundingClientRect();
            // Return {{x: refCenter.x, y: targetCenter.y}}
            return {{
                x: refRect.left + refRect.width / 2, 
                y: targetRect.top + targetRect.height / 2
            }};
        }})()"#,
        ref_selector.replace('\\', "\\\\").replace('\'', "\\'"),
        target_selector.replace('\\', "\\\\").replace('\'', "\\'")
    );

    let coords: Option<Value> = chaser.evaluate(&script).await?;

    if let Some(pos) = coords {
        let x = pos["x"]
            .as_f64()
            .ok_or_else(|| anyhow::anyhow!("Failed to get x"))?;
        let y = pos["y"]
            .as_f64()
            .ok_or_else(|| anyhow::anyhow!("Failed to get y"))?;

        // Use move_mouse_human which is available on ChaserPage
        chaser.move_mouse_human(x, y).await?;
    } else {
        crate::utils::log::log_line("Failed to calculate coordinates for vertical move");
    }

    Ok(())
}

#[allow(dead_code)]
pub async fn move_mouse_horizontal(
    chaser: &ChaserPage,
    ref_selector: &str,
    target_selector: &str,
) -> anyhow::Result<()> {
    // Escape standard JS characters for selectors
    let script = format!(
        r#"(() => {{
            const refEl = document.querySelector('{}');
            const targetEl = document.querySelector('{}');
            if (!refEl || !targetEl) return null;
            const refRect = refEl.getBoundingClientRect();
            const targetRect = targetEl.getBoundingClientRect();
            // Return {{x: targetCenter.x, y: refCenter.y}}
            return {{
                x: targetRect.left + targetRect.width / 2,
                y: refRect.top + refRect.height / 2 
            }};
        }})()"#,
        ref_selector.replace('\\', "\\\\").replace('\'', "\\'"),
        target_selector.replace('\\', "\\\\").replace('\'', "\\'")
    );

    let coords: Option<Value> = chaser.evaluate(&script).await?;

    if let Some(pos) = coords {
        let x = pos["x"]
            .as_f64()
            .ok_or_else(|| anyhow::anyhow!("Failed to get x"))?;
        let y = pos["y"]
            .as_f64()
            .ok_or_else(|| anyhow::anyhow!("Failed to get y"))?;

        // Use move_mouse_human which is available on ChaserPage
        chaser.move_mouse_human(x, y).await?;
    } else {
        crate::utils::log::log_line("Failed to calculate coordinates for horizontal move");
    }

    Ok(())
}

// End of file
