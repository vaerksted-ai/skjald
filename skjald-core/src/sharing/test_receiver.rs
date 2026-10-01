//! A real HTTP endpoint on a loopback port that records what it receives, for the delivery
//! tests. Mirrors the Tauri crate's `TestReceiver` (which is built on axum) with a few lines
//! of HTTP/1.1 over a tokio socket, so the core needs no server dependency even in tests.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A header value, comparable with `&str` and readable with `to_str()` like `http::HeaderValue`.
#[derive(Debug, Clone)]
pub struct HeaderValue(String);

impl HeaderValue {
    pub fn to_str(&self) -> Result<&str, std::convert::Infallible> {
        Ok(&self.0)
    }
}

impl PartialEq<str> for HeaderValue {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

#[derive(Debug, Clone, Default)]
pub struct Headers(HashMap<String, HeaderValue>);

impl Headers {
    pub fn get(&self, name: &str) -> Option<&HeaderValue> {
        self.0.get(&name.to_ascii_lowercase())
    }
}

#[derive(Debug, Clone)]
pub struct CapturedRequest {
    pub headers: Headers,
    pub body: String,
}

pub struct TestReceiver {
    pub url: String,
    captured: Arc<Mutex<Vec<CapturedRequest>>>,
    status: Arc<AtomicU16>,
}

impl TestReceiver {
    pub async fn start() -> Self {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let status = Arc::new(AtomicU16::new(200));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind test receiver");
        let port = listener.local_addr().expect("local addr").port();
        let (c, s) = (captured.clone(), status.clone());
        tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else { return };
                let (c, s) = (c.clone(), s.clone());
                tokio::spawn(async move {
                    let _ = serve(socket, c, s).await;
                });
            }
        });
        Self { url: format!("http://127.0.0.1:{port}/webhook"), captured, status }
    }

    /// The status code returned to this and every later request.
    pub fn set_status(&self, code: u16) {
        self.status.store(code, Ordering::SeqCst);
    }

    pub fn captured(&self) -> Vec<CapturedRequest> {
        self.captured.lock().expect("captured mutex").clone()
    }

    /// Polls until at least `n` requests arrived, or panics after `timeout`.
    pub async fn wait_for(&self, n: usize, timeout: Duration) {
        let start = std::time::Instant::now();
        loop {
            if self.captured().len() >= n {
                return;
            }
            if start.elapsed() > timeout {
                panic!("timed out waiting for {n} request(s); got {}", self.captured().len());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

async fn serve(
    mut socket: tokio::net::TcpStream,
    captured: Arc<Mutex<Vec<CapturedRequest>>>,
    status: Arc<AtomicU16>,
) -> std::io::Result<()> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head_end, content_length) = loop {
        let n = socket.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]).to_string();
            let len = head
                .lines()
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            break (pos + 4, len);
        }
    };
    while buf.len() < head_end + content_length {
        let n = socket.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let headers: HashMap<String, HeaderValue> = head
        .lines()
        .skip(1)
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), HeaderValue(v.trim().to_string())))
        .collect();
    let body = String::from_utf8_lossy(&buf[head_end..(head_end + content_length).min(buf.len())]).to_string();
    captured.lock().expect("captured mutex").push(CapturedRequest { headers: Headers(headers), body });

    let code = status.load(Ordering::SeqCst);
    let response = format!("HTTP/1.1 {code} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    socket.write_all(response.as_bytes()).await?;
    socket.shutdown().await
}
