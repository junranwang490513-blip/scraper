// 抖音专用真人化节奏：页面内动作短等待，视频之间稍长等待。

use rand::Rng;
use std::time::Duration;

use crate::config::get_config;

const DEFAULT_ACTION_MIN_MS: u64 = 800;
const DEFAULT_ACTION_MAX_MS: u64 = 1_800;
const DEFAULT_VIDEO_MIN_MS: u64 = 2_000;
const DEFAULT_VIDEO_MAX_MS: u64 = 5_000;

pub async fn between_actions() {
    let (min, max) = configured_range(true);
    sleep_random(min, max).await;
}

pub async fn between_videos() {
    let (min, max) = configured_range(false);
    sleep_random(min, max).await;
}

fn configured_range(action: bool) -> (u64, u64) {
    let pacing = get_config().douyin.and_then(|douyin| douyin.pacing);
    let (default_min, default_max) = if action {
        (DEFAULT_ACTION_MIN_MS, DEFAULT_ACTION_MAX_MS)
    } else {
        (DEFAULT_VIDEO_MIN_MS, DEFAULT_VIDEO_MAX_MS)
    };
    let min = pacing
        .as_ref()
        .and_then(|value| {
            if action {
                value.action_min_ms
            } else {
                value.video_min_ms
            }
        })
        .unwrap_or(default_min);
    let max = pacing
        .as_ref()
        .and_then(|value| {
            if action {
                value.action_max_ms
            } else {
                value.video_max_ms
            }
        })
        .unwrap_or(default_max)
        .max(min);
    (min, max)
}

async fn sleep_random(min_ms: u64, max_ms: u64) {
    let delay_ms = if min_ms == max_ms {
        min_ms
    } else {
        rand::thread_rng().gen_range(min_ms..=max_ms)
    };
    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_have_short_actions_and_longer_video_gaps() {
        assert!(DEFAULT_ACTION_MIN_MS <= DEFAULT_ACTION_MAX_MS);
        assert!(DEFAULT_ACTION_MAX_MS < DEFAULT_VIDEO_MAX_MS);
        assert!(DEFAULT_VIDEO_MIN_MS <= DEFAULT_VIDEO_MAX_MS);
    }
}
