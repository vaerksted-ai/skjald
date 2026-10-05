//! The Tauri host's side of `skjald_core`'s seams: events through `AppHandle::emit`, the app data
//! directory, the built-in model through the sidecar (desktop) or in-process engine (iOS), and
//! what follows a written outcome (markdown export, tag rules, the "outcome ready" notification).

use crate::summary::llm_client::TauriBuiltin;
use skjald_core::host::Host;
use skjald_core::llm::builtin::BoxFuture;
use skjald_core::outcome::{OutcomeEnv, OutcomeHooks};
use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, Runtime};

pub struct TauriHost<R: Runtime> {
    pub app: AppHandle<R>,
}

impl<R: Runtime> Host for TauriHost<R> {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        let _ = self.app.emit(event, payload);
    }

    fn app_data_dir(&self) -> PathBuf {
        self.app.path().app_data_dir().unwrap_or_default()
    }
}

struct TauriOutcomeHooks<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> OutcomeHooks for TauriOutcomeHooks<R> {
    fn outcome_written<'a>(&'a self, pool: &'a SqlitePool, meeting_id: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            crate::meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
            // Tag rule auto-send + the one "outcome ready" notification.
            tauri::async_runtime::spawn(crate::notifications::outcome_ready::handle_outcome_written(
                self.app.clone(),
                pool.clone(),
                meeting_id.to_string(),
            ));
        })
    }
}

pub fn outcome_env<R: Runtime>(app: &AppHandle<R>) -> OutcomeEnv {
    let host = TauriHost { app: app.clone() };
    let builtin = TauriBuiltin { app_data_dir: host.app_data_dir() };
    OutcomeEnv {
        host: Arc::new(host),
        builtin: Some(Arc::new(builtin)),
        hooks: Arc::new(TauriOutcomeHooks { app: app.clone() }),
    }
}
