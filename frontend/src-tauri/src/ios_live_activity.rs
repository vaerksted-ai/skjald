//! iOS Live Activity (Design C · Dynamic Island) bridge.
//!
//! Subscribes to the T2 `session-transition` event stream and calls the
//! Swift shim (`gen/apple/Sources/skjald/LiveActivityBridge.swift`) to
//! start / end the ActivityKit Live Activity. Desktop is a no-op via
//! `#[cfg(target_os = "ios")]` — the module compiles to nothing off-iOS.
//!
//! FOLLOW-UP for on-device testing (documented in the T9 PR):
//!   - Add the Widget Extension target to `gen/apple/project.yml` so the
//!     ActivityKit-registered `SessionRecordingAttributes` has a Widget
//!     implementation. Without the extension the `Activity<...>.request`
//!     call at Swift level fails silently.
//!   - Verify iOS 16.1 minimum deployment target in `tauri.ios.conf.json`.
//!   - Physical device (iPhone 14 Pro+) test — ActivityKit behaves
//!     differently on simulator.

#[cfg(target_os = "ios")]
use crate::database::repositories::{
    meeting::MeetingsRepository, state_store::SessionTransitionEvent,
};
#[cfg(target_os = "ios")]
use crate::state::AppState;
#[cfg(target_os = "ios")]
use chrono::DateTime;
#[cfg(target_os = "ios")]
use sqlx::SqlitePool;
#[cfg(target_os = "ios")]
use std::ffi::CString;
#[cfg(target_os = "ios")]
use tauri::{AppHandle, Listener, Manager, Runtime};
#[cfg(target_os = "ios")]
use tracing::warn;

#[cfg(target_os = "ios")]
extern "C" {
    fn skjald_ios_live_activity_start(
        meeting_id: *const std::os::raw::c_char,
        meeting_title: *const std::os::raw::c_char,
        started_at_epoch_seconds: i64,
    );
    fn skjald_ios_live_activity_end(meeting_id: *const std::os::raw::c_char);
}

/// Register the `session-transition` listener that drives the Live
/// Activity. Call once from `lib.rs` setup. No-op on non-iOS.
#[cfg(target_os = "ios")]
pub fn spawn_bridge<R: Runtime>(app: AppHandle<R>) {
    let app_for_handler = app.clone();
    app.listen("session-transition", move |event| {
        let payload = event.payload().to_string();
        let app_h = app_for_handler.clone();
        tauri::async_runtime::spawn(async move {
            match serde_json::from_str::<SessionTransitionEvent>(&payload) {
                Ok(ev) => handle(app_h, ev).await,
                Err(e) => warn!(
                    "ios_live_activity: failed to parse session-transition ({e}); raw={payload}"
                ),
            }
        });
    });
}

#[cfg(not(target_os = "ios"))]
pub fn spawn_bridge<R: tauri::Runtime>(_app: tauri::AppHandle<R>) {}

#[cfg(target_os = "ios")]
async fn handle<R: Runtime>(app: AppHandle<R>, event: SessionTransitionEvent) {
    match event.state.as_str() {
        "capturing" => {
            let pool = match app.try_state::<AppState>() {
                Some(s) => s.db_manager.pool().clone(),
                None => return,
            };
            let (title, started_at) = read_meeting_title_and_start(&pool, &event.meeting_id).await;
            if let (Ok(id_c), Ok(title_c)) =
                (CString::new(event.meeting_id.clone()), CString::new(title))
            {
                unsafe {
                    skjald_ios_live_activity_start(
                        id_c.as_ptr(),
                        title_c.as_ptr(),
                        started_at,
                    );
                }
            }
        }
        "saved" | "failed" | "stopped" => {
            if let Ok(id_c) = CString::new(event.meeting_id.clone()) {
                unsafe { skjald_ios_live_activity_end(id_c.as_ptr()) }
            }
        }
        _ => {}
    }
}

#[cfg(target_os = "ios")]
async fn read_meeting_title_and_start(pool: &SqlitePool, meeting_id: &str) -> (String, i64) {
    let meeting = MeetingsRepository::get_meeting_metadata(pool, meeting_id)
        .await
        .ok()
        .flatten();
    if meeting.is_none() {
        // Live Activity is about to render an empty title on the island —
        // warn loudly so the row-fetch race surfaces during dev, not on a
        // customer's Dynamic Island.
        tracing::warn!(
            "ios_live_activity: meeting {} not found for LiveActivity title lookup; \
             rendering with empty title (row-fetch race or backfill miss)",
            meeting_id
        );
    }
    let title = meeting.as_ref().map(|m| m.title.clone()).unwrap_or_default();
    let started = meeting
        .as_ref()
        .and_then(|m| m.started_at.as_deref())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|| chrono::Utc::now().timestamp());
    (title, started)
}
