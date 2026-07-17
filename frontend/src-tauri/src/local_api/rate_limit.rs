use crate::local_api::error::ApiError;
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Simple shared fixed-window limiter. Loopback-only + a single shared API key
/// means per-IP/per-key differentiation isn't needed for v1 — the real risk is
/// a misbehaving local script hammering the DB, not distributed abuse.
///
/// Uses a hand-rolled counter rather than `tower::limit::RateLimitLayer`: that
/// layer's produced service isn't `Clone` without also wrapping it in
/// `tower::buffer::Buffer`, which axum/hyper needs per-connection — not worth
/// the extra moving part for a bound this simple.
pub struct RateLimiterState {
    window: Mutex<(Instant, u32)>,
    limit: u32,
    window_secs: u64,
}

impl RateLimiterState {
    pub fn new(limit: u32, window_secs: u64) -> Arc<Self> {
        Arc::new(Self {
            window: Mutex::new((Instant::now(), 0)),
            limit,
            window_secs,
        })
    }

    fn check(&self) -> bool {
        let mut guard = self.window.lock().expect("rate limiter mutex poisoned");
        let (start, count) = &mut *guard;

        if start.elapsed() >= Duration::from_secs(self.window_secs) {
            *start = Instant::now();
            *count = 0;
        }

        if *count >= self.limit {
            false
        } else {
            *count += 1;
            true
        }
    }
}

pub async fn rate_limit(
    State(limiter): State<Arc<RateLimiterState>>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    if limiter.check() {
        Ok(next.run(req).await)
    } else {
        Err(ApiError::RateLimited)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_up_to_limit_then_denies() {
        let limiter = RateLimiterState::new(3, 60);
        assert!(limiter.check());
        assert!(limiter.check());
        assert!(limiter.check());
        assert!(!limiter.check());
        assert!(!limiter.check(), "stays denied without a window reset");
    }

    #[tokio::test]
    async fn resets_after_window_elapses() {
        let limiter = RateLimiterState::new(1, 1); // 1 request per 1s window
        assert!(limiter.check());
        assert!(!limiter.check());

        tokio::time::sleep(Duration::from_millis(1100)).await;

        assert!(limiter.check(), "should allow again once the window rolls over");
    }
}
