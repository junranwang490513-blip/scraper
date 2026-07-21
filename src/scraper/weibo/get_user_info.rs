use crate::scraper::weibo::params::WEIBO_PROFILE_URL;
use crate::scraper::weibo::storage::save_author_profile_from_user_json;
use crate::scraper::weibo::utils::{check_and_wait_for_user_action, is_logged_in};
use chaser_oxide::{Browser, ChaserPage, cdp::browser_protocol::network::EventResponseReceived};
use futures::StreamExt;
use serde_json::Value;
use std::time::Duration;
use tokio::time::{sleep, timeout};

const PROFILE_INFO_ENDPOINT_PREFIX: &str = "https://weibo.com/ajax/profile/info?uid=";
const RESPONSE_WAIT_TIMEOUT: Duration = Duration::from_secs(15);

fn parse_author_ids(author_ids: &str) -> Vec<&str> {
    author_ids
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .collect()
}

async fn wait_for_profile_info_response(
    chaser: &ChaserPage,
    request_url: &str,
) -> anyhow::Result<Option<Value>> {
    let mut response_events = chaser
        .raw_page()
        .event_listener::<EventResponseReceived>()
        .await?;

    let request_script = format!(
        r#"
        (async () => {{
            try {{
                const response = await fetch('{request_url}', {{ method: 'GET', credentials: 'include' }});
                const json = await response.json();
                return {{
                    fetch_ok: true,
                    status: response.status,
                    json: json
                }};
            }} catch (error) {{
                return {{
                    fetch_ok: false,
                    error: String(error)
                }};
            }}
        }})()
        "#
    );
    let fetch_result = chaser.evaluate(&request_script).await?;
    let fetch_result = fetch_result.unwrap_or(Value::Null);

    let fetch_ok = fetch_result
        .get("fetch_ok")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !fetch_ok {
        let error_message = fetch_result
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown fetch error");
        return Err(anyhow::anyhow!(
            "Browser fetch to profile info endpoint failed: {}",
            error_message
        ));
    }

    let fetched_json = fetch_result.get("json").cloned().unwrap_or(Value::Null);

    while let Ok(Some(event)) = timeout(RESPONSE_WAIT_TIMEOUT, response_events.next()).await {
        if event.response.url != request_url {
            continue;
        }
        return Ok(Some(fetched_json));
    }

    Ok(None)
}

pub async fn task_scrape_author_info(
    _browser: &Browser,
    chaser: &ChaserPage,
    author_ids: &str,
) -> anyhow::Result<()> {
    let ids = parse_author_ids(author_ids);
    if ids.is_empty() {
        return Err(anyhow::anyhow!("No author_id provided"));
    }

    for author_id in ids {
        crate::logln!("Starting Weibo author info scrape for: {}", author_id);

        if !author_id.chars().all(char::is_numeric) {
            crate::logerr!("Skipping non-numeric author_id: {}", author_id);
            continue;
        }

        let target_url = format!("{}/{}", WEIBO_PROFILE_URL, author_id);
        crate::logln!("Navigating to: {}", target_url);

        chaser.goto(&target_url).await?;

        // Keep this explicit wait to ensure profile page scripts settle.
        sleep(Duration::from_secs(5)).await;

        let _ = check_and_wait_for_user_action(chaser, 5000).await?;

        if !is_logged_in(chaser).await? {
            crate::logerr!(
                "Still not logged in after waiting, skipping author_id {}",
                author_id
            );
            continue;
        }

        let request_url = format!("{}{}", PROFILE_INFO_ENDPOINT_PREFIX, author_id);
        crate::logln!("Listening for network response: {}", request_url);

        let response_json = match wait_for_profile_info_response(chaser, &request_url).await {
            Ok(response) => response,
            Err(err) => {
                crate::logerr!(
                    "Failed to capture profile info response for {}: {}",
                    author_id,
                    err
                );
                continue;
            }
        };

        let Some(response_json) = response_json else {
            crate::logerr!(
                "No network response captured for profile info request: {}",
                request_url
            );
            continue;
        };

        let ok = response_json
            .get("ok")
            .and_then(|v| v.as_i64())
            .unwrap_or_default();

        if ok != 1 {
            crate::logerr!("Invalid profile info response for {}: ok={}", author_id, ok);
            continue;
        }

        let data = response_json.get("data").cloned().unwrap_or(Value::Null);
        let user_json = data
            .get("user")
            .or_else(|| response_json.get("user"))
            .cloned()
            .unwrap_or(Value::Null);

        if user_json.is_null() {
            crate::logerr!(
                "Profile info response for {} does not contain data.user",
                author_id
            );
            continue;
        }

        if let Err(err) = save_author_profile_from_user_json(author_id, &user_json).await {
            crate::logerr!("Failed to persist author info for {}: {}", author_id, err);
            continue;
        }
    }

    Ok(())
}
