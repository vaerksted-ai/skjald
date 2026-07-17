//! Shared helpers for `#[cfg(test)] mod tests` blocks across the crate.
//! Only compiled for test builds (see `#[cfg(test)]` on the `mod` declaration
//! in `lib.rs`).

use axum::body::Bytes;
use axum::extract::State as AxumState;
use axum::http::HeaderMap;
use axum::routing::post;
use axum::Router;
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::SqlitePool;
use std::net::TcpListener as StdTcpListener;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;

/// A migrated, in-memory SQLite pool for a single test. Pinned to exactly one
/// connection: SQLite's `:memory:` database is per-connection, so a pool that
/// could hand out a second connection would silently see an empty database.
pub async fn test_pool() -> SqlitePool {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("connect to in-memory sqlite db");

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("run migrations against test db");

    pool
}

/// Reserves a free loopback port by binding and immediately releasing it, for
/// tests that need to pick a port before handing it to code that binds its
/// own listener (and so can't just bind `127.0.0.1:0` itself).
pub fn free_port() -> u16 {
    StdTcpListener::bind("127.0.0.1:0")
        .expect("bind ephemeral port")
        .local_addr()
        .expect("read local addr")
        .port()
}

#[derive(Debug, Clone)]
pub struct CapturedRequest {
    pub headers: HeaderMap,
    pub body: String,
}

#[derive(Clone)]
struct ReceiverState {
    captured: Arc<Mutex<Vec<CapturedRequest>>>,
    status: Arc<AtomicU16>,
}

/// A real HTTP server on an ephemeral loopback port that records every
/// request it receives, for webhook delivery tests that need an actual
/// endpoint for `reqwest` (inside the code under test) to POST to.
pub struct TestReceiver {
    pub url: String,
    captured: Arc<Mutex<Vec<CapturedRequest>>>,
    status: Arc<AtomicU16>,
}

impl TestReceiver {
    pub async fn start() -> Self {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let status = Arc::new(AtomicU16::new(200));
        let state = ReceiverState {
            captured: captured.clone(),
            status: status.clone(),
        };

        let app = Router::new()
            .route("/webhook", post(handle_capture))
            .with_state(state);

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test receiver");
        let port = listener
            .local_addr()
            .expect("read test receiver local addr")
            .port();

        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Self {
            url: format!("http://127.0.0.1:{port}/webhook"),
            captured,
            status,
        }
    }

    /// Sets the HTTP status code returned to the next (and all subsequent)
    /// requests, for exercising the delivery worker's retry/failure paths.
    pub fn set_status(&self, code: u16) {
        self.status.store(code, Ordering::SeqCst);
    }

    pub fn captured(&self) -> Vec<CapturedRequest> {
        self.captured
            .lock()
            .expect("captured requests mutex poisoned")
            .clone()
    }

    /// Polls until at least `n` requests have been captured, or panics after
    /// `timeout`. Needed because delivery is fire-and-forget (`tokio::spawn`)
    /// on the code under test's side.
    pub async fn wait_for(&self, n: usize, timeout: Duration) {
        let start = std::time::Instant::now();
        loop {
            if self.captured().len() >= n {
                return;
            }
            if start.elapsed() > timeout {
                panic!(
                    "timed out waiting for {n} webhook request(s); got {}",
                    self.captured().len()
                );
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

async fn handle_capture(
    AxumState(state): AxumState<ReceiverState>,
    headers: HeaderMap,
    body: Bytes,
) -> axum::http::StatusCode {
    state
        .captured
        .lock()
        .expect("captured requests mutex poisoned")
        .push(CapturedRequest {
            headers,
            body: String::from_utf8_lossy(&body).to_string(),
        });

    axum::http::StatusCode::from_u16(state.status.load(Ordering::SeqCst))
        .unwrap_or(axum::http::StatusCode::OK)
}
