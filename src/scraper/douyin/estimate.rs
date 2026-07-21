// 评论采集耗时的保守区间估算；历史基线来自一个最终为 PARTIAL 的真实运行。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EstimateMinutes {
    pub low: u64,
    pub high: u64,
}

/// 单视频固定导航/打开评论区按 15–30 秒；每条 API 一级评论按 0.25–0.75 秒。
/// 二级评论很多、网络空转或风控会超出上限，因此输出只能作为规划区间。
pub fn estimate_minutes(comment_count: u64, video_count: u64) -> EstimateMinutes {
    if video_count == 0 {
        return EstimateMinutes { low: 0, high: 0 };
    }
    let low_seconds = video_count * 15 + comment_count.div_ceil(4);
    let high_seconds = video_count * 30 + comment_count * 3 / 4;
    EstimateMinutes {
        low: low_seconds.div_ceil(60),
        high: high_seconds.div_ceil(60),
    }
}

pub fn format_estimate(comment_count: u64, video_count: u64) -> String {
    let estimate = estimate_minutes(comment_count, video_count);
    format!(
        "estimated {}-{} min for ~{} API primary comments across {} video(s)",
        estimate.low, estimate.high, comment_count, video_count
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_contains_the_documented_real_sample() {
        let value = estimate_minutes(730, 1);
        assert!(value.low <= 4);
        assert!(value.high >= 4);
    }

    #[test]
    fn estimate_includes_per_video_overhead() {
        let one = estimate_minutes(0, 1);
        let ten = estimate_minutes(0, 10);
        assert!(ten.low > one.low);
        assert!(ten.high > one.high);
    }
}
