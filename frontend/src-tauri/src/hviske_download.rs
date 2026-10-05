//! The Danish model (hviske) for a design partner on the desktop: the same download the native app has
//! (`skjald_core::engines::hviske::download`), from Skjald Cloud for a signed-in account on the allow list.
//! The weights are CC BY-NC and are never on a public mirror or in the app, so without that account there is
//! nothing to fetch and the Settings row says so.
//!
//! The core reports progress as `model-download-progress` events; this keeps the last percent as well, so the
//! Settings screen can read it by polling like it does for the other models.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use skjald_core::engines::hviske::download::{self, DownloadError};
use skjald_core::host::Host;
use tauri::{AppHandle, Runtime, State};
use tokio_util::sync::CancellationToken;

use crate::onboarding::AppHandleHost;
use crate::state::AppState;

/// The running download's cancel token, if there is one.
static RUNNING: Mutex<Option<CancellationToken>> = Mutex::new(None);
/// The last percent reported (0 to 99), or -1 when nothing is downloading.
static PERCENT: AtomicI64 = AtomicI64::new(-1);

/// Forwards every event to the app and remembers the download's percent.
struct ProgressHost<R: Runtime>(AppHandleHost<R>);

impl<R: Runtime> Host for ProgressHost<R> {
    fn emit(&self, event: &str, payload: Value) {
        if event == "model-download-progress" {
            if let Some(p) = payload.get("progress").and_then(Value::as_i64) {
                PERCENT.store(p, Ordering::SeqCst);
            }
        }
        self.0.emit(event, payload);
    }

    fn app_data_dir(&self) -> std::path::PathBuf {
        self.0.app_data_dir()
    }
}

/// Downloads the Danish model. Returns when it is done, stopped or failed; an error carries a `code`
/// ("sign_in", "not_allowed", "not_offered", "failed") and the sentence to show, as JSON.
#[tauri::command]
pub async fn hviske_download_start<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<(), String> {
    let token = CancellationToken::new();
    {
        let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if running.is_some() {
            return Err(json!({ "code": "failed", "message": "The Danish model is already downloading." }).to_string());
        }
        *running = Some(token.clone());
    }
    PERCENT.store(0, Ordering::SeqCst);
    let host = ProgressHost(AppHandleHost(app));
    let result = download::download(&host, state.db_manager.pool(), &token).await;
    PERCENT.store(-1, Ordering::SeqCst);
    *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = None;
    match result {
        Ok(()) | Err(DownloadError::Cancelled) => Ok(()),
        Err(e) => Err(json!({ "code": e.code(), "message": e.message() }).to_string()),
    }
}

/// Stops a running download. What arrived is kept, and the next start continues from it.
#[tauri::command]
pub fn hviske_download_cancel() {
    if let Some(token) = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        token.cancel();
    }
}

/// `{ downloading, progress }`, for the Settings row.
#[tauri::command]
pub fn hviske_download_progress() -> Value {
    let p = PERCENT.load(Ordering::SeqCst);
    json!({ "downloading": p >= 0, "progress": p.max(0) })
}
