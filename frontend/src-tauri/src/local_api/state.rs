use sqlx::SqlitePool;
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;

struct RunningServer {
    port: u16,
    cancel: CancellationToken,
    handle: tauri::async_runtime::JoinHandle<()>,
}

/// Tracks the currently-running local API server, if any, so it can be
/// stopped/restarted at runtime (enable/disable/port change) without an app
/// restart. Managed as Tauri state (`.manage()`-d in `lib.rs`).
#[derive(Default)]
pub struct LocalApiRuntimeState {
    inner: Arc<RwLock<Option<RunningServer>>>,
}

impl LocalApiRuntimeState {
    pub async fn is_running(&self) -> bool {
        self.inner.read().await.is_some()
    }

    /// The port the server is actually bound to, if running — may briefly
    /// differ from the configured port during a restart.
    pub async fn running_port(&self) -> Option<u16> {
        self.inner.read().await.as_ref().map(|running| running.port)
    }

    /// Cancels the running server, if any, and waits for its task to exit so
    /// the port is actually released before this returns — otherwise an
    /// immediate `start()` on the same port (port change, disable+enable)
    /// could spuriously fail to bind while the old listener is still closing.
    pub async fn stop(&self) {
        if let Some(running) = self.inner.write().await.take() {
            running.cancel.cancel();
            let _ = running.handle.await;
        }
    }

    /// Stops any previously running instance, then binds a fresh server on
    /// `port`. Only records the server as running if the bind actually
    /// succeeds — on failure (e.g. port already in use) the error is
    /// propagated so callers don't report the API as enabled/running when
    /// nothing is actually listening.
    pub async fn start(&self, pool: SqlitePool, port: u16) -> std::io::Result<()> {
        self.stop().await;
        let (cancel, handle) = crate::local_api::server::spawn(pool, port).await?;
        *self.inner.write().await = Some(RunningServer {
            port,
            cancel,
            handle,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{free_port, test_pool};

    #[tokio::test]
    async fn start_serves_requests_then_stop_releases_the_port_for_a_restart() {
        let pool = test_pool().await;
        let runtime = LocalApiRuntimeState::default();
        let port = free_port();

        assert!(!runtime.is_running().await);

        runtime.start(pool.clone(), port).await.expect("start server");
        assert!(runtime.is_running().await);
        assert_eq!(runtime.running_port().await, Some(port));

        let url = format!("http://127.0.0.1:{port}/api/v1/health");
        let res = reqwest::get(&url).await.expect("request health endpoint");
        assert_eq!(res.status(), reqwest::StatusCode::OK);

        runtime.stop().await;
        assert!(!runtime.is_running().await);
        assert_eq!(runtime.running_port().await, None);
        assert!(
            reqwest::get(&url).await.is_err(),
            "server should no longer be reachable after stop()"
        );

        // stop() only returns once the listener's task has actually exited, so
        // rebinding the exact same port here should never spuriously fail.
        runtime
            .start(pool, port)
            .await
            .expect("restart on the same port after stop()");
        assert!(runtime.is_running().await);
        let res = reqwest::get(&url).await.expect("request health endpoint again");
        assert_eq!(res.status(), reqwest::StatusCode::OK);

        runtime.stop().await;
    }
}
