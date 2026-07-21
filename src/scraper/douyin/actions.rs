// 浏览器动作原语（复用核心）
// 抖音 DOM class 频繁变动：选择器优先 data-e2e 属性，其次按可见文本匹配；
// 所有点击走 click_human（真实鼠标轨迹），所有滚动走 scroll_human / 容器内 scrollBy。
// 硬规则：本模块原语自身不检查风控状态（分层设计）——
// 调用方必须先调 guard::ensure_not_blocked / detect_block_state 确认无阻塞。

use std::time::Duration;

use anyhow::Context;
use chaser_oxide::ChaserPage;
use serde_json::Value;
use tokio::time::sleep;

use crate::logln;

/// 把 Rust 字符串安全注入 JS（防注入/转义问题）
fn js_string(s: &str) -> String {
    serde_json::to_string(s).expect("string is always JSON-serializable")
}

/// 元素是否存在
pub async fn element_exists(chaser: &ChaserPage, selector: &str) -> anyhow::Result<bool> {
    let script = format!("Boolean(document.querySelector({}))", js_string(selector));
    Ok(chaser
        .evaluate(&script)
        .await
        .with_context(|| format!("CDP DOM query failed for selector {selector}"))?
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

/// 轮询等待元素出现，返回是否在超时内出现
pub async fn wait_for_selector(
    chaser: &ChaserPage,
    selector: &str,
    max_wait: Duration,
) -> anyhow::Result<bool> {
    let deadline = tokio::time::Instant::now() + max_wait;
    loop {
        if element_exists(chaser, selector).await? {
            return Ok(true);
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(false);
        }
        sleep(Duration::from_millis(250)).await;
    }
}

/// 取元素可见部分的中心视口坐标（与视口无交集或不可见返回 None）。
/// 注意：必须削到视口内 —— 抖音用户页 body 不滚动，高元素的几何中心常在视口外，
/// 直接用会把鼠标移到无效位置（已造成过滚轮作用到错误容器的翻页停滞 bug）。
async fn element_center(chaser: &ChaserPage, selector: &str) -> anyhow::Result<Option<(f64, f64)>> {
    let script = format!(
        r#"(() => {{
            const el = document.querySelector({sel});
            if (!el) return null;
            const r = el.getBoundingClientRect();
            if (r.width === 0 || r.height === 0) return null;
            const left = Math.max(r.left, 0);
            const top = Math.max(r.top, 0);
            const right = Math.min(r.right, window.innerWidth);
            const bottom = Math.min(r.bottom, window.innerHeight);
            if (right <= left || bottom <= top) return null;
            return {{ x: (left + right) / 2, y: (top + bottom) / 2 }};
        }})()"#,
        sel = js_string(selector)
    );
    let pos = chaser
        .evaluate(&script)
        .await
        .with_context(|| format!("CDP element-center query failed for selector {selector}"))?;
    Ok(extract_xy(pos))
}

fn extract_xy(pos: Option<Value>) -> Option<(f64, f64)> {
    let pos = pos?;
    let x = pos.get("x")?.as_f64()?;
    let y = pos.get("y")?.as_f64()?;
    Some((x, y))
}

/// 人类化点击选择器命中的元素中心。返回是否点击成功。
pub async fn click_selector(chaser: &ChaserPage, selector: &str) -> anyhow::Result<bool> {
    match element_center(chaser, selector).await? {
        Some((x, y)) => {
            chaser
                .click_human(x, y)
                .await
                .with_context(|| format!("CDP human click failed for selector {selector}"))?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// 按可见文本点击元素（在 container_selector 范围内找 tag 元素）。
/// exact=true 精确匹配 textContent.trim()，false 为包含匹配。
/// 抖音的「展开更多」有两套 class，「视频」tab 无稳定选择器 —— 文本匹配是主策略。
pub async fn click_by_text(
    chaser: &ChaserPage,
    container_selector: &str,
    tags: &str,
    text: &str,
    exact: bool,
) -> anyhow::Result<bool> {
    let script = format!(
        r#"(() => {{
            const container = document.querySelector({container});
            if (!container) return null;
            const target = {text};
            for (const el of container.querySelectorAll({tags})) {{
                const t = (el.textContent || '').trim();
                const hit = {exact} ? (t === target) : t.includes(target);
                if (!hit) continue;
                const r = el.getBoundingClientRect();
                if (r.width === 0 || r.height === 0) continue;
                return {{ x: r.left + r.width / 2, y: r.top + r.height / 2 }};
            }}
            return null;
        }})()"#,
        container = js_string(container_selector),
        tags = js_string(tags),
        text = js_string(text),
        exact = exact,
    );
    let pos = chaser
        .evaluate(&script)
        .await
        .with_context(|| format!("CDP text-coordinate query failed for text '{text}'"))?;
    match extract_xy(pos) {
        Some((x, y)) => {
            chaser
                .click_human(x, y)
                .await
                .with_context(|| format!("CDP human click failed for text '{text}'"))?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// 按文本正则点击容器内第 skip 个之后、当前视口内可见的匹配元素。
/// 返回是否点击成功。用于评论区「展开N条回复」这类文本带数字的按钮；
/// skip 用于跳过已判定失败的按钮（失败按钮 DOM 不变化，按文档序计数即可）。
pub async fn click_by_text_regex(
    chaser: &ChaserPage,
    container_selector: &str,
    tags: &str,
    pattern: &str,
    skip: u32,
) -> anyhow::Result<bool> {
    let script = format!(
        r#"(() => {{
            const container = document.querySelector({container});
            if (!container) return null;
            const re = new RegExp({pattern});
            let n = 0;
            for (const el of container.querySelectorAll({tags})) {{
                const t = (el.textContent || '').trim();
                if (!re.test(t)) continue;
                const r = el.getBoundingClientRect();
                if (r.width === 0 || r.height === 0) continue;
                const x = r.left + r.width / 2;
                const y = r.top + r.height / 2;
                // 只点当前视口内可见的（click_human 需要视口坐标）
                if (y < 0 || y > window.innerHeight || x < 0 || x > window.innerWidth) continue;
                if (n++ < {skip}) continue;
                return {{ x, y }};
            }}
            return null;
        }})()"#,
        container = js_string(container_selector),
        tags = js_string(tags),
        pattern = js_string(pattern),
        skip = skip,
    );
    let pos = chaser.evaluate(&script).await.with_context(|| {
        format!("CDP regex-coordinate query failed for pattern '{pattern}' (skip={skip})")
    })?;
    match extract_xy(pos) {
        Some((x, y)) => {
            chaser.click_human(x, y).await.with_context(|| {
                format!("CDP human click failed for pattern '{pattern}' (skip={skip})")
            })?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// 把容器内第 skip 个匹配文本正则的元素滚动到视口中央（scrollIntoView）。
/// 返回是否找到目标。用于评论区展开按钮：回复加载后按钮会被推到视口外，
/// 必须先滚进视口才能用 click_human 点击（视口坐标）。
pub async fn scroll_into_view_by_text_regex(
    chaser: &ChaserPage,
    container_selector: &str,
    tags: &str,
    pattern: &str,
    skip: u32,
) -> anyhow::Result<bool> {
    let script = format!(
        r#"(() => {{
            const container = document.querySelector({container});
            if (!container) return false;
            const re = new RegExp({pattern});
            let n = 0;
            for (const el of container.querySelectorAll({tags})) {{
                const t = (el.textContent || '').trim();
                if (!re.test(t)) continue;
                const r = el.getBoundingClientRect();
                if (r.width === 0 || r.height === 0) continue;
                if (n++ < {skip}) continue;
                el.scrollIntoView({{ block: 'center', behavior: 'instant' }});
                return true;
            }}
            return false;
        }})()"#,
        container = js_string(container_selector),
        tags = js_string(tags),
        pattern = js_string(pattern),
        skip = skip,
    );
    Ok(chaser
        .evaluate(&script)
        .await
        .with_context(|| {
            format!("CDP scroll-into-view failed for pattern '{pattern}' (skip={skip})")
        })?
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

/// 容器内滚动（评论面板、作品网格等）。容器不存在时回退整页 scroll_human。
pub async fn scroll_container(
    chaser: &ChaserPage,
    container_selector: &str,
    delta_y: i32,
) -> anyhow::Result<()> {
    // 优先鼠标悬停到容器可见区域中心再用真实滚轮（更接近人类行为）
    if let Some((x, y)) = element_center(chaser, container_selector).await? {
        chaser.move_mouse_human(x, y).await.with_context(|| {
            format!("CDP mouse move failed before scrolling {container_selector}")
        })?;
        chaser.scroll_human(delta_y).await.with_context(|| {
            format!("CDP wheel scroll failed for {container_selector} by {delta_y}px")
        })?;
        return Ok(());
    }
    chaser
        .scroll_human(delta_y)
        .await
        .with_context(|| format!("CDP page wheel scroll fallback failed by {delta_y}px"))?;
    Ok(())
}

/// 读取滚动容器度量：[scrollTop, scrollHeight, clientHeight]（容器不存在返回 None）
async fn scroll_metrics(
    chaser: &ChaserPage,
    selector: &str,
) -> anyhow::Result<Option<(f64, f64, f64)>> {
    let script = format!(
        r#"(() => {{
            const el = document.querySelector({sel});
            if (!el) return null;
            return {{ st: el.scrollTop, sh: el.scrollHeight, ch: el.clientHeight }};
        }})()"#,
        sel = js_string(selector)
    );
    let v = chaser.evaluate(&script).await?;
    let Some(v) = v else { return Ok(None) };
    let get = |k: &str| v.get(k).and_then(Value::as_f64);
    Ok(match (get("st"), get("sh"), get("ch")) {
        (Some(st), Some(sh), Some(ch)) => Some((st, sh, ch)),
        _ => None,
    })
}

/// 把滚动容器滚到当前内容底部（人类滚轮循环）。
/// 背景：抖音用户页 window 不滚动，懒加载由滚动容器触底触发；
/// 固定 delta 追不上已加载内容，必须滚到底才能触发下一页请求。
/// 返回是否到达底部（容器不存在时回退整页滚动一次并返回 false）。
pub async fn scroll_container_to_bottom(
    chaser: &ChaserPage,
    container_selector: &str,
    max_steps: u32,
) -> anyhow::Result<bool> {
    const BOTTOM_MARGIN: f64 = 5.0;

    if scroll_metrics(chaser, container_selector).await?.is_none() {
        // 容器不存在：回退整页滚动（选择器失效时至少保持旧行为）
        chaser.scroll_human(1200).await?;
        return Ok(false);
    }

    let mut last_top = -1.0f64;
    for _ in 0..max_steps {
        let Some((st, sh, ch)) = scroll_metrics(chaser, container_selector).await? else {
            return Ok(false);
        };
        if st + ch >= sh - BOTTOM_MARGIN {
            return Ok(true); // 已到底（相对当前已加载内容）
        }
        if (st - last_top).abs() < 1.0 {
            return Ok(false); // 滚不动了（可能被遮罩/弹窗拦截），交给调用方处理
        }
        last_top = st;

        // 悬停到容器可见中心，真实滚轮一次（幅度≈一屏）
        if let Some((x, y)) = element_center(chaser, container_selector).await? {
            chaser.move_mouse_human(x, y).await?;
        }
        chaser.scroll_human(ch as i32).await?;
        sleep(Duration::from_millis(400)).await;
    }
    Ok(false)
}

/// 选取 scrollHeight 最大的 `.route-scroll-container`（页面里可能有多个，空壳会误判已到底）
fn scrollable_route_container_script(body: &str) -> String {
    format!(
        r#"(() => {{
            let best = null, bestDelta = 0;
            for (const el of document.querySelectorAll('.route-scroll-container')) {{
                const delta = el.scrollHeight - el.clientHeight;
                if (delta > bestDelta) {{ bestDelta = delta; best = el; }}
            }}
            if (!best) return null;
            {body}
        }})()"#
    )
}

/// 读取最佳 route-scroll-container 度量
async fn route_scroll_metrics(chaser: &ChaserPage) -> anyhow::Result<Option<(f64, f64, f64)>> {
    let script = scrollable_route_container_script(
        "return { st: best.scrollTop, sh: best.scrollHeight, ch: best.clientHeight };",
    );
    let v = chaser.evaluate(&script).await?;
    let Some(v) = v else { return Ok(None) };
    let get = |k: &str| v.get(k).and_then(Value::as_f64);
    Ok(match (get("st"), get("sh"), get("ch")) {
        (Some(st), Some(sh), Some(ch)) if sh > 0.0 || ch > 0.0 => Some((st, sh, ch)),
        _ => None,
    })
}

/// 搜索页翻页滚动：选中可滚的 `.route-scroll-container`，滚到底并把最后一个视频链接滚进视口。
pub async fn scroll_search_for_more(chaser: &ChaserPage, max_steps: u32) -> anyhow::Result<bool> {
    let before = route_scroll_metrics(chaser).await?;

    let reached = scroll_route_container_to_bottom(chaser, max_steps).await?;

    let nudged = chaser
        .evaluate(
            r#"(() => {
                let best = null, bestDelta = 0;
                for (const el of document.querySelectorAll('.route-scroll-container')) {
                    const delta = el.scrollHeight - el.clientHeight;
                    if (delta > bestDelta) { bestDelta = delta; best = el; }
                }
                if (!best) return false;
                const links = [...best.querySelectorAll('a[href*="/video/"]')];
                if (!links.length) return false;
                links[links.length - 1].scrollIntoView({ block: 'end', behavior: 'instant' });
                return true;
            })()"#,
        )
        .await?
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // 滚轮未移动 scrollTop 时，直接推进最佳容器
    if let (Some((st, sh, ch)), Some((b_st, _, _))) = (route_scroll_metrics(chaser).await?, before)
    {
        if b_st < 1.0 && st < 1.0 && sh > ch + 5.0 {
            let script = scrollable_route_container_script(
                "best.scrollTop = Math.min(best.scrollTop + best.clientHeight, best.scrollHeight); return true;",
            );
            let _ = chaser.evaluate(&script).await?;
        }
    }

    let after = route_scroll_metrics(chaser).await?;
    logln!(
        "Search scroll: before={before:?} after={after:?} reached_bottom={reached} nudged_last={nudged}"
    );
    Ok(reached)
}

/// 把最佳 route-scroll-container 滚到当前内容底部
async fn scroll_route_container_to_bottom(
    chaser: &ChaserPage,
    max_steps: u32,
) -> anyhow::Result<bool> {
    const BOTTOM_MARGIN: f64 = 5.0;

    let Some((_, sh, ch)) = route_scroll_metrics(chaser).await? else {
        chaser.scroll_human(1200).await?;
        return Ok(false);
    };
    if sh <= ch + BOTTOM_MARGIN {
        return Ok(false); // 容器不可滚或未渲染完
    }

    let mut last_top = -1.0f64;
    for _ in 0..max_steps {
        let Some((st, sh, ch)) = route_scroll_metrics(chaser).await? else {
            return Ok(false);
        };
        if st + ch >= sh - BOTTOM_MARGIN {
            return Ok(true);
        }
        if (st - last_top).abs() < 1.0 && last_top >= 0.0 {
            return Ok(false);
        }
        last_top = st;

        // 悬停到最佳容器可见中心再滚
        let hover = scrollable_route_container_script(
            r#"const r = best.getBoundingClientRect();
               const left = Math.max(r.left, 0), top = Math.max(r.top, 0);
               const right = Math.min(r.right, window.innerWidth);
               const bottom = Math.min(r.bottom, window.innerHeight);
               if (right <= left || bottom <= top) return null;
               return { x: (left + right) / 2, y: (top + bottom) / 2 };"#,
        );
        if let Some((x, y)) = extract_xy(chaser.evaluate(&hover).await?) {
            chaser.move_mouse_human(x, y).await?;
        }
        chaser.scroll_human(ch as i32).await?;
        sleep(Duration::from_millis(400)).await;
    }
    Ok(false)
}

/// 读取整页滚动度量：[scrollY, viewportHeight, scrollHeight]
async fn page_scroll_metrics(chaser: &ChaserPage) -> anyhow::Result<Option<(f64, f64, f64)>> {
    let v = chaser
        .evaluate(
            r#"({ st: window.scrollY, ch: window.innerHeight,
                 sh: Math.max(document.documentElement.scrollHeight, document.body ? document.body.scrollHeight : 0) })"#,
        )
        .await?;
    let Some(v) = v else { return Ok(None) };
    let get = |k: &str| v.get(k).and_then(Value::as_f64);
    Ok(match (get("st"), get("sh"), get("ch")) {
        (Some(st), Some(sh), Some(ch)) => Some((st, sh, ch)),
        _ => None,
    })
}

/// 把整页（window/body 滚动的页面，如搜索结果页）滚到当前内容底部。
/// 与 scroll_container_to_bottom 相同的策略：人类滚轮循环 + 无进展检测。
/// 返回是否到达底部。
pub async fn scroll_page_to_bottom(chaser: &ChaserPage, max_steps: u32) -> anyhow::Result<bool> {
    const BOTTOM_MARGIN: f64 = 5.0;

    let mut last_top = -1.0f64;
    for _ in 0..max_steps {
        let Some((st, sh, ch)) = page_scroll_metrics(chaser).await? else {
            return Ok(false);
        };
        if st + ch >= sh - BOTTOM_MARGIN {
            return Ok(true); // 已到底（相对当前已加载内容）
        }
        if (st - last_top).abs() < 1.0 && last_top >= 0.0 {
            return Ok(false); // 滚不动了（遮罩/弹窗拦截），交给调用方处理
        }
        last_top = st;

        chaser.scroll_human(ch as i32).await?;
        sleep(Duration::from_millis(400)).await;
    }
    Ok(false)
}

/// 页面中是否存在包含指定文本的可见元素（「暂时没有更多了」到底判定等）
pub async fn visible_text_exists(
    chaser: &ChaserPage,
    container_selector: &str,
    text: &str,
) -> anyhow::Result<bool> {
    let script = format!(
        r#"(() => {{
            const root = document.querySelector({container}) || document.body;
            if (!root) return false;
            return (root.innerText || '').includes({text});
        }})()"#,
        container = js_string(container_selector),
        text = js_string(text),
    );
    Ok(chaser
        .evaluate(&script)
        .await
        .with_context(|| format!("CDP visible-text query failed for '{text}'"))?
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

/// 统计选择器命中的元素数量
pub async fn count_elements(chaser: &ChaserPage, selector: &str) -> anyhow::Result<u64> {
    let script = format!("document.querySelectorAll({}).length", js_string(selector));
    Ok(chaser
        .evaluate(&script)
        .await?
        .and_then(|v| v.as_u64())
        .unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_string_escapes_safely() {
        // 单引号、双引号、反斜杠、换行都必须被安全转义
        assert_eq!(js_string("a'b"), r#""a'b""#);
        assert_eq!(js_string(r#"a"b"#), r#""a\"b""#);
        assert_eq!(js_string("a\\b"), r#""a\\b""#);
        assert_eq!(js_string("展开更多"), r#""展开更多""#);
    }

    #[test]
    fn extracts_center_coordinates() {
        let pos = serde_json::json!({"x": 10.5, "y": 20.0});
        assert_eq!(extract_xy(Some(pos)), Some((10.5, 20.0)));
        assert_eq!(extract_xy(Some(Value::Null)), None);
        assert_eq!(extract_xy(None), None);
    }
}
