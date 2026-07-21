use rand::Rng;
use std::time::Duration;
use tokio::time::sleep;

/// Smart sleep with two-layer randomization
/// - 10% chance: sleep 30 seconds (cooling down)
/// - 90% chance: sleep 1-5 seconds randomly
pub async fn smart_sleep() {
    let mut rng = rand::thread_rng();
    if rng.gen_range(0.0..1.0) < 0.1 {
        // 10% chance: sleep 30 seconds
        crate::utils::log::log_line("  Cooling down for 30 seconds...");
        sleep(Duration::from_secs(30)).await;
    } else {
        // 90% chance: sleep 1-5 seconds randomly
        let sleep_time = 1.0 + (rng.gen_range(0.0..1.0) * 4.0);
        sleep(Duration::from_secs_f64(sleep_time)).await;
    }
}
