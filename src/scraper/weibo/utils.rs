use chaser_oxide::ChaserPage;
use serde_json::Value;
use std::time::Duration;
use tokio::time::sleep;

pub async fn is_logged_in(chaser: &ChaserPage) -> anyhow::Result<bool> {
    // Check if user is logged in by looking for profile link (existing logic for weibo.com)
    /*
     * checks on the page whether it has an a tag with a classname starts with "_alink_"
     * and href is in the format for "/u/[numeric_only_part]"
     * inside the element with class "woo-box-alignCenter woo-box-justifyCenter"
     */
    let script = r#"
        (() => {
            const containers = document.querySelectorAll('.woo-box-alignCenter.woo-box-justifyCenter');
            for (const container of containers) {
                const links = container.querySelectorAll('a[class^="_alink_"]');
                for (const link of links) {
                    const href = link.getAttribute('href');
                    // Check if href matches /u/[numeric_only_part]
                    if (href && /^\/u\/\d+$/.test(href)) {
                        return true;
                    }
                }
            }
            return false;
        })()
    "#;

    let result: Option<Value> = chaser.evaluate(script).await?;

    let logged_in = result.and_then(|v| v.as_bool()).unwrap_or(false);

    if logged_in {
        crate::utils::log::log_line("Weibo (.com): User is logged in");
    } else {
        crate::utils::log::log_line("Weibo (.com): User is not logged in");
    }

    Ok(logged_in)
}

pub async fn check_and_wait_for_user_action(
    chaser: &ChaserPage,
    timeout_ms: u64,
) -> anyhow::Result<bool> {
    sleep(Duration::from_millis(timeout_ms)).await;

    // Check if logged in using the common logic
    let logged_in = is_logged_in(chaser).await?;

    if !logged_in {
        crate::utils::log::log_line("Weibo (.com): Not logged in. Please log in...");
        crate::utils::log::log_line("Press Enter after you have completed the required steps...");
        let mut buffer = String::new();
        let _ = std::io::stdin().read_line(&mut buffer);
        crate::utils::log::log_line("Continuing...");
        return Ok(true);
    }

    Ok(false)
}

#[allow(dead_code)]
pub async fn wait_until_logged_in(chaser: &ChaserPage, timeout_ms: u64) -> anyhow::Result<()> {
    loop {
        let logged_in = is_logged_in(chaser).await?;
        if logged_in {
            break;
        }

        // Wait and check for blocking actions
        let _ = check_and_wait_for_user_action(chaser, timeout_ms).await?;
    }
    Ok(())
}
