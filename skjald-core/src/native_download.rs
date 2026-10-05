//! A model file fetched by the host's own transfer service instead of by this crate's HTTP client.
//!
//! On iOS a download that runs inside the app stops when the phone locks or the app is left (the process is
//! suspended and its connection dies). The system's background transfer service (`URLSession` with a background
//! configuration) keeps going and wakes the app when it is done, so the Swift app registers one here and the
//! model downloads (`onboarding::speech`, `onboarding::builtin_ai`) hand it the address and the final path.
//! Without one registered (desktop, tests) nothing changes: the crate downloads with its own client.
//!
//! The host moves the finished file to `dest` itself; the caller validates it (size, magic) as before.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[async_trait::async_trait]
pub trait FileDownloader: Send + Sync {
    /// Fetches `url` to `dest` and returns when it is there, whole. `key` names the transfer for `received` and
    /// `cancel`. Dropping the future does not stop the transfer: it is meant to outlive the app.
    async fn download(&self, key: String, url: String, dest: String, expected_bytes: u64) -> Result<(), String>;
    /// Bytes received so far by the transfer `key` (0 when unknown).
    fn received(&self, key: String) -> u64;
    /// Stops the transfer `key`.
    fn cancel(&self, key: String);
}

static DOWNLOADER: Mutex<Option<Arc<dyn FileDownloader>>> = Mutex::new(None);

/// Registers (or, with `None`, removes) the host's downloader.
pub fn set_downloader(d: Option<Arc<dyn FileDownloader>>) {
    *DOWNLOADER.lock().unwrap_or_else(|e| e.into_inner()) = d;
}

pub fn downloader() -> Option<Arc<dyn FileDownloader>> {
    DOWNLOADER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// How a native download ended when it was not a success.
#[derive(Debug, PartialEq)]
pub enum NativeError {
    Cancelled,
    Failed(String),
}

/// Runs `d` for `url` -> `dest` and reports progress: `on_bytes` gets the bytes received since its last call, about
/// twice a second. `is_cancelled` is polled at the same pace; when it turns true the transfer is stopped and
/// `Cancelled` returned.
pub async fn run(
    d: &Arc<dyn FileDownloader>,
    url: &str,
    dest: &Path,
    expected_bytes: u64,
    is_cancelled: impl Fn() -> bool,
    mut on_bytes: impl FnMut(u64),
) -> Result<(), NativeError> {
    let key = dest.to_string_lossy().into_owned();
    let transfer = d.download(key.clone(), url.to_string(), key.clone(), expected_bytes);
    tokio::pin!(transfer);
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut reported = 0u64;
    loop {
        tokio::select! {
            result = &mut transfer => {
                let got = d.received(key.clone()).max(reported);
                on_bytes(got - reported);
                return result.map_err(NativeError::Failed);
            }
            _ = tick.tick() => {
                if is_cancelled() {
                    d.cancel(key.clone());
                    return Err(NativeError::Cancelled);
                }
                let got = d.received(key.clone());
                if got > reported {
                    on_bytes(got - reported);
                    reported = got;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    struct Fake {
        received: AtomicU64,
        cancelled: AtomicBool,
        finish: bool,
    }

    #[async_trait::async_trait]
    impl FileDownloader for Fake {
        async fn download(&self, _key: String, _url: String, _dest: String, expected: u64) -> Result<(), String> {
            if !self.finish {
                // A transfer that outlives the test unless it is cancelled.
                tokio::time::sleep(Duration::from_secs(30)).await;
                return Ok(());
            }
            for step in 1..=4u64 {
                self.received.store(expected * step / 4, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            Ok(())
        }
        fn received(&self, _key: String) -> u64 {
            self.received.load(Ordering::SeqCst)
        }
        fn cancel(&self, _key: String) {
            self.cancelled.store(true, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn progress_adds_up_to_the_bytes_received() {
        let fake: Arc<dyn FileDownloader> =
            Arc::new(Fake { received: AtomicU64::new(0), cancelled: AtomicBool::new(false), finish: true });
        let mut total = 0u64;
        run(&fake, "https://x/y", Path::new("/tmp/y"), 1000, || false, |n| total += n).await.unwrap();
        assert_eq!(total, 1000);
    }

    #[tokio::test]
    async fn cancelling_stops_the_transfer() {
        let fake = Arc::new(Fake { received: AtomicU64::new(0), cancelled: AtomicBool::new(false), finish: false });
        let as_dyn: Arc<dyn FileDownloader> = fake.clone();
        let result = run(&as_dyn, "https://x/y", Path::new("/tmp/y"), 1000, || true, |_| {}).await;
        assert_eq!(result, Err(NativeError::Cancelled));
        assert!(fake.cancelled.load(Ordering::SeqCst));
    }
}
