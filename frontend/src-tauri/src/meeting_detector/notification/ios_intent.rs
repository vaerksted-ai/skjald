//! iOS notification-action → capture handoff (T10).
//!
//! Beat 1 of the shape spec: **start-on-join is deterministic.** Tapping
//! Record on the iOS calendar reminder synchronously writes an `intended`
//! row via `StateStore` (T2) and returns the meeting id so the frontend
//! can deep-link straight into capture.
//!
//! The notification-action handler in the JS layer (`IosShell.tsx`) is
//! the only caller today; on cold-start the deep-link routing needs
//! device-side wiring that lives in the tauri-plugin-notification Swift
//! target — that's out of scope for this Rust command, and documented as
//! a follow-up in the T10 PR description.

use crate::audio::lifecycle_adapter;
use crate::database::repositories::state_store::IntentSource;
use tauri::{AppHandle, Runtime};

/// Write an `intended` row for a session started from a notification tap.
/// Returns the meeting id so the frontend can navigate into the capture
/// view with it in the URL.
///
/// Sync-critical (arch spec §2): the row must exist before the JS layer
/// tears down the notification handler, so a slow app cold-start still
/// leaves an `intended` row the ship metric counts.
#[tauri::command]
pub async fn record_from_ios_notification<R: Runtime>(
    app: AppHandle<R>,
    meeting_title: String,
    platform: Option<String>,
) -> Result<String, String> {
    let id = lifecycle_adapter::record_start_intent(
        &app,
        IntentSource::IosNotification,
        meeting_title,
        platform,
        None,
    )
    .await
    .map_err(|e| format!("record_from_ios_notification: {}", e))?;
    Ok(id)
}
