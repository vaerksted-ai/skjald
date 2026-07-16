use sqlx::SqlitePool;
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;

struct RunningServer {
    port: u16,
    cancel: CancellationToken,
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

    pub async fn stop(&self) {
        if let Some(running) = self.inner.write().await.take() {
            running.cancel.cancel();
        }
    }

    /// Stops any previously running instance, then binds a fresh server on `port`.
    pub async fn start(&self, pool: SqlitePool, port: u16) {
        self.stop().await;
        let cancel = crate::local_api::server::spawn(pool, port);
        *self.inner.write().await = Some(RunningServer { port, cancel });
    }
}
