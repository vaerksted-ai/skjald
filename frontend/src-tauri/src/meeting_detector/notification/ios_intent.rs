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

/// T=0 timer intent (T11 · Beat 3). Called when the meeting-start timer
/// fires. If an `intended` row for `existing_meeting_id` already exists
/// (user tapped Record on the 15-min reminder — T10), promotes it in
/// place with `IntentSource::MeetingStartT0`. Otherwise mints a fresh
/// row. Idempotent on repeated fires (the row's state stays `intended`
/// until capture actually starts).
///
/// Locked call from Magnus (shape spec §Decisions, 2026-08-27): hold
/// recording until meeting start, signal "Recording started" at t=0.
/// The Live Activity (T9) only blooms when the row transitions to
/// `capturing` — this handler just writes intent.
#[tauri::command]
pub async fn record_from_meeting_start<R: Runtime>(
    app: AppHandle<R>,
    meeting_title: String,
    platform: Option<String>,
    existing_meeting_id: Option<String>,
) -> Result<String, String> {
    let id = lifecycle_adapter::record_start_intent(
        &app,
        IntentSource::MeetingStartT0,
        meeting_title,
        platform,
        existing_meeting_id,
    )
    .await
    .map_err(|e| format!("record_from_meeting_start: {}", e))?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    // The tauri command wrappers take `AppHandle<R>` which we can't
    // synthesize outside a running Tauri app, so this suite tests the
    // observable properties we can — the frozen intent-source contract.
    // The end-to-end path (JS tap → command → StateStore) is covered by
    // the T2 transition-table test on the StateStore side.

    use crate::database::repositories::state_store::IntentSource;

    #[test]
    fn intent_source_serializes_as_ios_notification() {
        // Frozen contract: T4 analytics reads this exact string off the
        // meeting row's intent_source column to bucket the funnel and
        // arch §4 keys off it in the projection payload.
        assert_eq!(IntentSource::IosNotification.as_str(), "ios-notification");
    }

    #[test]
    fn intent_source_serializes_as_meeting_start_t0() {
        // T11's t=0 path uses MeetingStartT0 — locked by T4 analytics
        // and the `session_intended` funnel bucket.
        assert_eq!(IntentSource::MeetingStartT0.as_str(), "meeting-start-t=0");
    }
}
