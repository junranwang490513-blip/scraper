// CDP 被动响应收集器（复用核心）
// 硬规则：先 arm 后动作 —— 必须在任何可能触发目标请求的导航/点击之前调用
// `ResponseCollector::arm`，否则会丢失页面预加载的响应（历史 P0-2 的根因）。

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine;
use chaser_oxide::ChaserPage;
use chaser_oxide::cdp::browser_protocol::network::{EventResponseReceived, GetResponseBodyParams};
use futures::StreamExt;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

use crate::logerr;
use crate::scraper::douyin::params::{COMMENT_LIST_PATH, COMMENT_REPLY_PATH, url_path_matches};

/// body 就绪等待：EventResponseReceived 到达时 body 可能尚未落地
/// （需等 Network.loadingFinished），实测小延迟后取一次即可，失败再重试一次。
const BODY_READY_DELAY: Duration = Duration::from_millis(400);
const BODY_RETRY_DELAY: Duration = Duration::from_millis(800);

/// 一条被捕获的目标响应
#[derive(Debug)]
pub struct CollectedResponse {
    pub url: String,
    pub body: Value,
}

impl CollectedResponse {
    /// 判断该响应是否命中某个 endpoint path
    pub fn matches(&self, endpoint_path: &str) -> bool {
        url_path_matches(&self.url, endpoint_path)
    }
}

/// 被动响应收集器：后台任务监听 CDP EventResponseReceived，
/// 按 path 过滤后抓取 body 并解析为 JSON，经 channel 送回。
/// 生命周期约束：collector 依赖创建它的 ChaserPage 的连接存活，
/// 调用方必须保证 ChaserPage 在 collector 使用期间不被关闭。
pub struct ResponseCollector {
    rx: mpsc::UnboundedReceiver<CollectedResponse>,
    // 内部缓冲：等待期间收到的其他目标响应暂存于此，不丢弃
    buffer: VecDeque<CollectedResponse>,
    // 一级评论列表接口返回空 body 的次数。二级回复不能作为首批列表异常的证据。
    empty_primary_comment_body_count: Arc<AtomicUsize>,
    handle: JoinHandle<()>,
}

impl ResponseCollector {
    /// 启动收集器。target_paths 为要捕获的 endpoint path 列表（按 path 匹配，忽略 host）。
    pub async fn arm(chaser: &ChaserPage, target_paths: &[&str]) -> anyhow::Result<Self> {
        let mut events = chaser
            .raw_page()
            .event_listener::<EventResponseReceived>()
            .await?;
        let page = chaser.raw_page().clone();
        let paths: Vec<String> = target_paths.iter().map(|s| s.to_string()).collect();
        let (tx, rx) = mpsc::unbounded_channel();
        let empty_primary_comment_body_count = Arc::new(AtomicUsize::new(0));
        let worker_empty_primary_comment_body_count = Arc::clone(&empty_primary_comment_body_count);

        let handle = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                let url = event.response.url.clone();
                if !paths.iter().any(|p| url_path_matches(&url, p)) {
                    continue;
                }

                // 严格按 EventResponseReceived 到达顺序取 body。翻页状态依赖顺序，
                // 若每条响应再 spawn，body 就绪时间不同会使旧页反而后到。
                let request_id = event.request_id.clone();
                sleep(BODY_READY_DELAY).await;

                let mut body_result = page
                    .execute(GetResponseBodyParams::new(request_id.clone()))
                    .await;
                if body_result.is_err() {
                    sleep(BODY_RETRY_DELAY).await;
                    body_result = page.execute(GetResponseBodyParams::new(request_id)).await;
                }

                let raw = match body_result {
                    Ok(resp) => {
                        if resp.result.base64_encoded {
                            match base64::engine::general_purpose::STANDARD
                                .decode(&resp.result.body)
                            {
                                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                                Err(e) => {
                                    logerr!("Failed to base64-decode body for {url}: {e}");
                                    continue;
                                }
                            }
                        } else {
                            resp.result.body.clone()
                        }
                    }
                    Err(e) => {
                        logerr!("Failed to fetch response body for {url}: {e}");
                        continue;
                    }
                };

                match parse_body_json(&raw) {
                    Some(body) => {
                        let _ = tx.send(CollectedResponse { url, body });
                    }
                    None => {
                        if raw.trim().is_empty()
                            && url_path_matches(&url, COMMENT_LIST_PATH)
                            && !url_path_matches(&url, COMMENT_REPLY_PATH)
                        {
                            worker_empty_primary_comment_body_count.fetch_add(1, Ordering::Relaxed);
                        }
                        logerr!("Non-JSON body for {url} (len={})", raw.len());
                    }
                }
            }
        });

        Ok(Self {
            rx,
            buffer: VecDeque::new(),
            empty_primary_comment_body_count,
            handle,
        })
    }

    /// 收集器启动后，目标接口返回空 body 的累计次数。
    pub fn empty_primary_comment_body_count(&self) -> usize {
        self.empty_primary_comment_body_count
            .load(Ordering::Relaxed)
    }

    /// 非阻塞取出目前已捕获的全部响应（含内部缓冲）
    pub fn drain(&mut self) -> Vec<CollectedResponse> {
        let mut out: Vec<CollectedResponse> = self.buffer.drain(..).collect();
        while let Ok(resp) = self.rx.try_recv() {
            out.push(resp);
        }
        out
    }

    /// 等待下一条命中指定 path 的响应（带超时）。
    /// 等待期间收到的其他目标响应会进入内部缓冲，不会丢失。
    pub async fn wait_for_path(
        &mut self,
        endpoint_path: &str,
        max_wait: Duration,
    ) -> Option<CollectedResponse> {
        // 先查缓冲
        if let Some(pos) = self.buffer.iter().position(|r| r.matches(endpoint_path)) {
            return self.buffer.remove(pos);
        }

        let deadline = Instant::now() + max_wait;
        loop {
            let remaining = deadline.checked_duration_since(Instant::now())?;
            match timeout(remaining, self.rx.recv()).await {
                Ok(Some(resp)) => {
                    if resp.matches(endpoint_path) {
                        return Some(resp);
                    }
                    self.buffer.push_back(resp);
                }
                Ok(None) | Err(_) => return None,
            }
        }
    }
}

impl Drop for ResponseCollector {
    fn drop(&mut self) {
        // 停掉后台监听任务
        self.handle.abort();
    }
}

/// 解析响应 body 为 JSON。兼容流式分块响应（综合搜索 stream endpoint）：
/// 整体解析失败时，按行尝试解析首个合法 JSON 对象。
fn parse_body_json(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }
    // 流式响应：多段 JSON 拼接，收集所有可解析的行为数组
    let chunks: Vec<Value> = trimmed
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .collect();
    if chunks.is_empty() {
        None
    } else {
        Some(Value::Array(chunks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_chunked_json_bodies() {
        // 常规 JSON
        let v = parse_body_json(r#"{"status_code":0,"has_more":1}"#).unwrap();
        assert_eq!(v["has_more"], 1);

        // 流式分块（多行 JSON）
        let v = parse_body_json("{\"a\":1}\n{\"b\":2}").unwrap();
        assert!(v.is_array());
        assert_eq!(v.as_array().unwrap().len(), 2);

        // 非 JSON
        assert!(parse_body_json("<html></html>").is_none());
        assert!(parse_body_json("").is_none());
    }
}
