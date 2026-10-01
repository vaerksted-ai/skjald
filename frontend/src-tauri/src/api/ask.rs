//! "Ask": a question about one session (or every session the user still keeps), answered by the
//! model the user configured for outcomes, with citations to timestamped transcript lines.
//!
//! The logic (prompting, retrieval, citation validation, the "not in the transcript" state)
//! moved to `skjald_core::ask`, which the native app calls too. This file is the Tauri command.

use crate::state::AppState;
use crate::summary::llm_client::TauriBuiltin;
use skjald_core::host::Host;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, Runtime, State};

pub use skjald_core::ask::{AskAnswer, AskCitation};

struct TauriHost<'a, R: Runtime> {
    app: &'a AppHandle<R>,
}

impl<R: Runtime> Host for TauriHost<'_, R> {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        use tauri::Emitter;
        let _ = self.app.emit(event, payload);
    }

    fn app_data_dir(&self) -> PathBuf {
        self.app.path().app_data_dir().unwrap_or_default()
    }
}

/// Answers a question about one session (`meeting_id`) or, with none, about
/// every session the user still keeps. One synchronous, non-streaming
/// completion with the model configured for outcomes; it can take from a few
/// seconds (cloud) to a minute or more (a small on-device model). There is no
/// cancel: dropping the call does not stop the model.
#[tauri::command]
pub async fn api_ask<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: Option<String>,
    question: String,
    language: Option<String>,
) -> Result<AskAnswer, String> {
    let pool = state.db_manager.pool().clone();
    let host = TauriHost { app: &app };
    let builtin = TauriBuiltin { app_data_dir: host.app_data_dir() };
    skjald_core::ask::ask(&pool, &host, Some(&builtin), meeting_id, question, language).await
}
