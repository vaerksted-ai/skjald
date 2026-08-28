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
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::state_store::IntentSource;
use crate::state::AppState;
use tauri::{AppHandle, Manager, Runtime};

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
/// fires.
///
/// **Promote-if-exists**: if `existing_meeting_id` points at a row already
/// in state `intended` (the T10 15-min tap wrote it earlier), the command
/// returns the existing id **without** re-emitting a session-transition or
/// re-writing intent_source. This is the anti-duplication path the T11
/// reviewer called out: firing a second `session_intended` for the same
/// meeting would multiply the analytics funnel and confuse downstream
/// projections (T4/T6/T7/T9).
///
/// Otherwise (no existing row, or existing row not in `intended`) it mints
/// a fresh intent via `StateStore::transition_to_intended` with
/// `IntentSource::MeetingStartT0`.
///
/// Locked call from Magnus (shape spec §Decisions, 2026-08-27): hold
/// recording until meeting start, signal "Recording started" at t=0. The
/// Live Activity (T9) only blooms when the row transitions to `capturing` —
/// this handler just writes intent.
#[tauri::command]
pub async fn record_from_meeting_start<R: Runtime>(
    app: AppHandle<R>,
    meeting_title: String,
    platform: Option<String>,
    existing_meeting_id: Option<String>,
) -> Result<String, String> {
    // Promote-if-exists: look up the row before writing. If it's already
    // `intended`, treat the t=0 tap as a no-op reference — no session-
    // transition event fires, no source overwrite. Downstream `mark_capturing`
    // will bloom the Live Activity when capture actually starts.
    if let Some(ref mid) = existing_meeting_id {
        let state = app
            .try_state::<AppState>()
            .ok_or_else(|| "AppState not initialised".to_string())?;
        let pool = state.db_manager.pool();
        match MeetingsRepository::get_lifecycle_state(pool, mid).await {
            Ok(Some(s)) if s == "intended" => {
                log::debug!(
                    "record_from_meeting_start: {} already intended, promote is a no-op",
                    mid
                );
                return Ok(mid.clone());
            }
            Ok(_) | Err(_) => {
                // Row missing or in a non-intended state — fall through to
                // transition_to_intended, which handles the legacy-NULL
                // promote path and returns a clear error otherwise.
            }
        }
    }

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
