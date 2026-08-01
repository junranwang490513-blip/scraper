// 风控/登录守卫（复用核心）
// 硬规则：风控是一等阻塞状态。检测到验证码/滑块/登录墙时必须停止一切滚动与点击；
// headed 模式等人工清除（带超时），headless 模式 fail fast。

use std::time::Duration;

use anyhow::Context;
use chaser_oxide::ChaserPage;
use tokio::time::sleep;

use crate::{logerr, logln};

/// 页面阻塞状态
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockState {
    /// 无阻塞，可以继续操作
    Clear,
    /// 风控（验证码/滑块/verify 跳转），附检测来源说明
    RiskControl(String),
    /// 登录弹窗或登录墙
    LoginRequired(String),
}

impl BlockState {
    pub fn is_clear(&self) -> bool {
        matches!(self, BlockState::Clear)
    }
}

/// URL 是否命中风控路径（纯函数，可单测）
pub fn is_risk_control_url(url: &str) -> bool {
    // 只看 path 部分，避免 query 误判
    let path = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.find('/').map(|i| &rest[i..]))
        .unwrap_or(url);
    let path = path.split(['?', '#']).next().unwrap_or(path);

    const RISK_PATH_FRAGMENTS: [&str; 5] = [
        "/verify",
        "/captcha",
        "/passport/check",
        "/passport/verify",
        "/sec_verify",
    ];
    RISK_PATH_FRAGMENTS.iter().any(|frag| path.contains(frag))
}

/// iframe URL 是否是抖音风控验证中心。
///
/// 这类无感验证通常不改主页面 URL，也不一定渲染传统 captcha class；只检查
/// 顶层 URL/可见滑块会漏掉它，并导致评论接口持续返回空 body。
pub fn is_risk_control_frame_url(url: &str) -> bool {
    let normalized = url.to_ascii_lowercase();
    const RISK_FRAME_FRAGMENTS: [&str; 3] =
        ["rc-verifycenter", "rmc-nocaptcha", "verifycenter/captcha"];
    RISK_FRAME_FRAGMENTS
        .iter()
        .any(|fragment| normalized.contains(fragment))
}

fn should_block_risk_frame(url: &str, visible: bool, after_empty_body: bool) -> bool {
    is_risk_control_frame_url(url) && (visible || after_empty_body)
}

/// 检测当前页面阻塞状态：URL 风控路径 + DOM 验证码容器 + 登录弹窗/登录墙
pub async fn detect_block_state(chaser: &ChaserPage) -> anyhow::Result<BlockState> {
    detect_block_state_inner(chaser, false).await
}

/// `include_hidden_risk_frame` 只在目标接口已返回空 body 时启用，避免把健康页面
/// 可能预加载的隐藏无感验证 iframe 单独误判为正在风控。
async fn detect_block_state_inner(
    chaser: &ChaserPage,
    include_hidden_risk_frame: bool,
) -> anyhow::Result<BlockState> {
    // 1. URL 检测
    if let Some(url) = chaser.url().await.context("CDP current-URL query failed")? {
        if is_risk_control_url(&url) {
            return Ok(BlockState::RiskControl(format!("risk-control URL: {url}")));
        }
    }

    // 2. DOM 检测（一次 evaluate 拿全部信号，减少往返）
    let signals = chaser
        .evaluate(
            r#"(() => {
                const visible = (el) => {
                    if (!el) return false;
                    const r = el.getBoundingClientRect();
                    return r.width > 0 && r.height > 0;
                };
                // 验证码/滑块容器（class 含 captcha/slider 模式）
                const captcha = document.querySelector(
                    '[class*="captcha"], [id*="captcha"], [class*="vc-slide"], [class*="slider-verify"]'
                );
                // 登录弹窗
                const loginPanel = document.querySelector('#login-panel-new');
                // 登录墙文本
                const loginWall = document.body
                    && document.body.innerText.includes('登录后即可搜索更多精彩视频');
                const riskFrame = Array.from(document.querySelectorAll('iframe[src]'))
                    .find((frame) => {
                        const src = String(frame.getAttribute('src') || frame.src || '').toLowerCase();
                        return src.includes('rc-verifycenter')
                            || src.includes('rmc-nocaptcha')
                            || src.includes('verifycenter/captcha');
                    });
                return {
                    captcha_visible: visible(captcha),
                    risk_frame_src: riskFrame
                        ? String(riskFrame.getAttribute('src') || riskFrame.src || '')
                        : null,
                    risk_frame_visible: visible(riskFrame),
                    login_panel_visible: visible(loginPanel),
                    login_wall: Boolean(loginWall),
                };
            })()"#,
        )
        .await
        .context("CDP block-state DOM query failed")?
        .unwrap_or_default();

    if signals
        .get("captcha_visible")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Ok(BlockState::RiskControl(
            "visible captcha/slider container".into(),
        ));
    }
    if let Some(frame_src) = signals.get("risk_frame_src").and_then(|v| v.as_str()) {
        let frame_visible = signals
            .get("risk_frame_visible")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if should_block_risk_frame(frame_src, frame_visible, include_hidden_risk_frame) {
            return Ok(BlockState::RiskControl(format!(
                "risk-control iframe mounted (visible={frame_visible}): {frame_src}"
            )));
        }
    }
    if signals
        .get("login_panel_visible")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Ok(BlockState::LoginRequired(
            "login panel #login-panel-new visible".into(),
        ));
    }
    if signals
        .get("login_wall")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Ok(BlockState::LoginRequired("login wall text present".into()));
    }

    Ok(BlockState::Clear)
}

/// 阻塞时等待人工清除（headed 模式）。每 poll_interval 检测一次，超时返回 Err。
/// 期间不做任何页面操作（硬规则）。
pub async fn wait_until_clear(
    chaser: &ChaserPage,
    max_wait: Duration,
    poll_interval: Duration,
) -> anyhow::Result<()> {
    wait_until_clear_inner(chaser, max_wait, poll_interval, false).await
}

async fn wait_until_clear_inner(
    chaser: &ChaserPage,
    max_wait: Duration,
    poll_interval: Duration,
    include_hidden_risk_frame: bool,
) -> anyhow::Result<()> {
    let start = tokio::time::Instant::now();
    loop {
        let state = detect_block_state_inner(chaser, include_hidden_risk_frame).await?;
        if state.is_clear() {
            return Ok(());
        }

        if start.elapsed() >= max_wait {
            logerr!("Block state not cleared within {:?}: {:?}", max_wait, state);
            anyhow::bail!("Page blocked and not cleared by human within timeout: {state:?}");
        }

        logln!(
            "Page blocked ({state:?}); waiting for human action... ({}s elapsed)",
            start.elapsed().as_secs()
        );
        sleep(poll_interval).await;
    }
}

/// 便捷入口：检测 + 阻塞则等待清除
pub async fn ensure_not_blocked(chaser: &ChaserPage, max_wait: Duration) -> anyhow::Result<()> {
    let state = detect_block_state(chaser).await?;
    if state.is_clear() {
        return Ok(());
    }
    logln!("Detected block state: {state:?}");
    wait_until_clear(chaser, max_wait, Duration::from_secs(5)).await
}

/// 评论接口已经返回空 body 后的加强检测。
/// 此时隐藏验证 iframe 与异常响应同时出现，按高置信度风控处理。
pub async fn ensure_not_blocked_after_empty_body(
    chaser: &ChaserPage,
    max_wait: Duration,
) -> anyhow::Result<()> {
    // 可见验证码仍可由人处理，沿用正常等待逻辑。
    let visible_state = detect_block_state(chaser).await?;
    if !visible_state.is_clear() {
        logln!("Detected visible block state after empty response: {visible_state:?}");
        return wait_until_clear(chaser, max_wait, Duration::from_secs(5)).await;
    }

    // 隐藏无感验证没有可靠的人工“已解除”视觉信号；立即停止批次并保留进度，
    // 比继续逐视频空转或固定等待 5 分钟更安全。
    let hidden_state = detect_block_state_inner(chaser, true).await?;
    if hidden_state.is_clear() {
        return Ok(());
    }
    logerr!("Detected hidden block state after empty comment response: {hidden_state:?}");
    anyhow::bail!(
        "Comment API returned an empty body while a hidden risk-control iframe was mounted; stopping this batch to preserve resumable progress: {hidden_state:?}"
    )
}

/// 登录态检测：登录后 douyin 会种 httpOnly 的 sessionid cookie（JS 读不到，走 CDP）。
/// 须在已导航到 douyin 页面后调用（CDP 只返回匹配当前 URL 的 cookie）。
pub async fn is_logged_in(chaser: &ChaserPage) -> anyhow::Result<bool> {
    let cookies = chaser
        .raw_page()
        .get_cookies()
        .await
        .context("CDP login-cookie query failed")?;
    Ok(cookies
        .iter()
        .any(|c| c.name == "sessionid" && !c.value.is_empty()))
}

/// 登录动作：未登录时提示人工在 headed 窗口扫码，轮询等待 sessionid 出现。
/// 超时报错（headless 场景等同 fail fast，提示用 headed + browser_profile 预热登录态）。
pub async fn ensure_logged_in(chaser: &ChaserPage, max_wait: Duration) -> anyhow::Result<()> {
    if is_logged_in(chaser).await? {
        logln!("Login state OK (sessionid cookie present)");
        return Ok(());
    }

    logln!("Not logged in; please scan the QR code in the browser window...");
    let start = tokio::time::Instant::now();
    loop {
        sleep(Duration::from_secs(5)).await;
        if is_logged_in(chaser).await? {
            logln!("Login detected after {}s", start.elapsed().as_secs());
            return Ok(());
        }
        if start.elapsed() >= max_wait {
            anyhow::bail!(
                "Not logged in within {max_wait:?}; rerun in headed mode with a persistent browser_profile and scan the QR code"
            );
        }
        logln!(
            "Waiting for QR-code login... ({}s elapsed)",
            start.elapsed().as_secs()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_risk_control_urls() {
        assert!(is_risk_control_url("https://www.douyin.com/verify?from=x"));
        assert!(is_risk_control_url(
            "https://sso.douyin.com/passport/check/abc"
        ));
        assert!(is_risk_control_url("https://www.douyin.com/sec_verify"));
        assert!(is_risk_control_url("https://x.com/captcha/index.html"));

        assert!(!is_risk_control_url("https://www.douyin.com/user/MS4wLjAB"));
        assert!(!is_risk_control_url("https://www.douyin.com/video/123"));
        // query 里出现关键词不算风控
        assert!(!is_risk_control_url(
            "https://www.douyin.com/user/x?from=/verify"
        ));
    }

    #[test]
    fn detects_risk_control_iframe_urls() {
        // 2026-07-21 实际空转现场中挂载的无感验证 iframe。
        assert!(is_risk_control_frame_url(
            "https://lf-rc1.yhgfb-cn-static.com/obj/rc-verifycenter/rmc-nocaptcha/1.0.0.44/index.html"
        ));

        assert!(!is_risk_control_frame_url(
            "https://www.douyin.com/passport/web/login/"
        ));
        assert!(!is_risk_control_frame_url("about:blank"));

        let risk_frame =
            "https://lf-rc1.yhgfb-cn-static.com/obj/rc-verifycenter/rmc-nocaptcha/index.html";
        assert!(should_block_risk_frame(risk_frame, true, false));
        // 隐藏常驻 iframe 不能单独阻塞健康页面。
        assert!(!should_block_risk_frame(risk_frame, false, false));
        // 只有已经观察到目标评论接口空 body 后，隐藏 iframe 才升级为阻塞。
        assert!(should_block_risk_frame(risk_frame, false, true));
    }
}
