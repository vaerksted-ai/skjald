//! iOS notification-action → cold-start deep-link routing (T10 + T11).
//!
//! Beat 1 of the session-recording-lifecycle bet: start-on-join is
//! deterministic. When the user taps Record on a calendar reminder on
//! iOS, `IosShell.tsx`'s `onAction` handler invokes
//! `record_from_ios_notification` to write the intent row synchronously,
//! then routes into capture. See `ios_intent.rs`.
//!
//! Cold-start hole: if iOS launches the app *from* a notification-action
//! tap (force-quit → tap), the tauri-plugin-notification Swift delegate's
//! `didReceive(response:)` fires early in launch — often before
//! `IosShell` has mounted and called `onAction()`. Without buffering,
//! the tap is dropped and the deep-link into capture is lost.
//!
//! This module is the Rust-side receiver of that buffer:
//! - `install_cold_start_action_capture` installs an early Tauri event
//!   listener on the plugin's `notification-action-performed` event from
//!   `setup()`. Runs before the WebView is up, so any tap forwarded from
//!   the Swift delegate is caught into `PendingTapStore`.
//! - `take_pending_ios_notification_tap` is the Tauri command
//!   `IosShell.tsx` calls from its mount effect (before subscribing to
//!   live `onAction` events); the drained tap is dispatched through the
//!   same code path as a foreground tap so the ship metric counts the
//!   intent exactly once.
//!
//! Beat 3 (T11) plumbing: the buffered tap also carries the `t=0`
//! marker + `eventStartMs` correlation key so the JS drain can route to
//! `record_from_meeting_start` and (if a fresh WebView session holds the
//! T10 stashed id) pass `existing_meeting_id` to promote instead of mint.
//!
//! Verification note (physical-device follow-up): tauri-plugin-notification
//! 2.3.1 (see Cargo.toml) forwards `didReceive(response:)` payloads via
//! the Tauri event bus, but the exact event name + payload shape has
//! shifted across plugin versions. If the physical iPhone smoke test
//! (bet DoD) shows cold-start taps aren't being buffered, the fix is a
//! small Swift shim in `frontend/src-tauri/gen/apple/Sources/` that
//! emits our event name explicitly from `didReceive(response:)` — see
//! Apple's UNUserNotificationCenterDelegate docs referenced in the T10
//! brief and the PR #53 REQUIRES FOLLOW-UP list.

use std::sync::Mutex;

use anyhow::Result;
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use tauri::{AppHandle, Listener, Manager, Runtime};

use crate::meeting_detector::types::{DetectedMeeting, TrackedRecordingState};

/// tauri-plugin-notification 2.3.1's iOS delegate forwards
/// `didReceive(response:)` through the Tauri event bus under this name.
/// See the module-level verification note.
const NOTIFICATION_ACTION_EVENT: &str = "notification-action-performed";

/// Matches `MEETING_REMINDER_ACTION_RECORD` in
/// `frontend/src/lib/calendarReminders.ts` — kept as a literal so this
/// Rust listener stays independent of the frontend package layout.
const RECORD_ACTION_ID: &str = "record";

/// Matches `MEETING_REMINDER_EXTRA_T0` in
/// `frontend/src/lib/calendarReminders.ts` — kept as a literal for the
/// same reason. Presence of this key with value `"1"` marks the t=0
/// meeting-start reminder (T11) so the JS drain routes to
/// `record_from_meeting_start` instead of the T10 general path.
const T0_MARKER_KEY: &str = "meeting-start-fired";

/// One captured tap of a notification action button. Cross-serialized
/// with the JS side (camelCase) so `IosShell.tsx` can drain and dispatch
/// through the same code path as a foreground tap.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingNotificationTap {
    pub action_id: String,
    pub meeting_title: Option<String>,
    pub platform: Option<String>,
    pub meeting_link: Option<String>,
    /// Epoch-ms of the event's `startAt`, stringified. Carried through
    /// so the JS drain can look up the T10-stashed intent id in
    /// sessionStorage under `sr:intent:${eventStartMs}` and pass it as
    /// `existing_meeting_id` to `record_from_meeting_start` (T11 promote
    /// path). Absent on legacy reminders that predate the T11 scheduler.
    pub event_start_ms: Option<String>,
    /// True when the buffered tap was on the t=0 meeting-start reminder
    /// (extras carried `meeting-start-fired: "1"`). The JS drain uses
    /// this to route to `record_from_meeting_start` (T11) vs.
    /// `record_from_ios_notification` (T10).
    pub is_meeting_start: bool,
}

/// Single-slot buffer. Only the most recent unhandled cold-start tap is
/// kept — if multiple actions were delivered before drain, the last one
/// wins. Multiple pre-drain taps in practice would require several
/// notifications acted on in the same launch window, which iOS itself
/// does not surface (`didReceive` fires per response, not batched).
#[derive(Default)]
struct PendingTapStore(Mutex<Option<PendingNotificationTap>>);

/// Legacy meeting-detector notification hook. `platform::ios::enumerate_windows`
/// never returns any windows, so this is unreachable in practice — kept only
/// so the `cfg` matrix stays buildable via `mod.rs`'s cross-platform
/// `show_meeting_notification` re-export.
pub async fn show_meeting_notification<R: Runtime>(
    _app: AppHandle<R>,
    meeting: DetectedMeeting,
    _tracked_recording: TrackedRecordingState,
) -> Result<()> {
    debug!(
        "Meeting notifications are not implemented on iOS (detected: {})",
        meeting.platform.label()
    );
    Ok(())
}

/// Install the cold-start action-capture listener + shared buffer state.
/// Idempotent-safe to call at most once; `AppHandle::manage` panics on
/// re-register, so this must be called exactly once from Tauri `setup()`.
pub fn install_cold_start_action_capture<R: Runtime>(app: &AppHandle<R>) {
    app.manage(PendingTapStore::default());

    let app_handle = app.clone();
    app.listen_any(NOTIFICATION_ACTION_EVENT, move |event| {
        let payload_str = event.payload();
        let payload: JsonValue = match serde_json::from_str(payload_str) {
            Ok(v) => v,
            Err(err) => {
                warn!(
                    "[ios cold-start] failed to parse notification-action payload ({}): {}",
                    err, payload_str
                );
                return;
            }
        };

        let action_id = payload
            .get("actionId")
            .and_then(JsonValue::as_str)
            .unwrap_or_default();
        if action_id != RECORD_ACTION_ID {
            return;
        }

        let extra = payload
            .get("notification")
            .and_then(|n| n.get("extra"))
            .cloned()
            .unwrap_or(JsonValue::Null);
        let read_str = |key: &str| -> Option<String> {
            extra
                .get(key)
                .and_then(JsonValue::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };

        let is_meeting_start = extra
            .get(T0_MARKER_KEY)
            .and_then(JsonValue::as_str)
            .map(|s| s == "1")
            .unwrap_or(false);

        let tap = PendingNotificationTap {
            action_id: action_id.to_string(),
            meeting_title: read_str("title"),
            platform: read_str("platform"),
            meeting_link: read_str("meetingLink"),
            event_start_ms: read_str("eventStartMs"),
            is_meeting_start,
        };

        if let Some(store) = app_handle.try_state::<PendingTapStore>() {
            match store.0.lock() {
                Ok(mut guard) => {
                    info!(
                        "[ios cold-start] buffered notification tap (title={:?}, platform={:?}, isMeetingStart={})",
                        tap.meeting_title, tap.platform, tap.is_meeting_start
                    );
                    *guard = Some(tap);
                }
                Err(err) => {
                    warn!("[ios cold-start] PendingTapStore mutex poisoned: {}", err);
                }
            }
        }
    });
}

/// Drain (take + clear) any buffered cold-start notification tap.
/// `IosShell.tsx` calls this from its mount effect before subscribing to
/// live `onAction` events; the drained payload is dispatched through the
/// same downstream path as a foreground tap.
///
/// Returns `None` when nothing is buffered (the common case — the app
/// was foregrounded, not launched from a notification tap).
#[tauri::command]
pub fn take_pending_ios_notification_tap<R: Runtime>(
    app: AppHandle<R>,
) -> Option<PendingNotificationTap> {
    let store = app.try_state::<PendingTapStore>()?;
    store.0.lock().ok()?.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_tap_serializes_camel_case_for_js_consumer() {
        // IosShell.tsx types the drained payload with camelCase field
        // names; if a rename or `serde(rename_all)` change breaks that,
        // this assertion fires before it reaches a device build.
        let tap = PendingNotificationTap {
            action_id: "record".to_string(),
            meeting_title: Some("Standup".to_string()),
            platform: Some("zoom".to_string()),
            meeting_link: None,
            event_start_ms: Some("1735689600000".to_string()),
            is_meeting_start: true,
        };
        let json = serde_json::to_string(&tap).unwrap();
        assert!(json.contains("\"actionId\":\"record\""));
        assert!(json.contains("\"meetingTitle\":\"Standup\""));
        assert!(json.contains("\"platform\":\"zoom\""));
        assert!(json.contains("\"meetingLink\":null"));
        assert!(json.contains("\"eventStartMs\":\"1735689600000\""));
        assert!(json.contains("\"isMeetingStart\":true"));
    }

    #[test]
    fn pending_tap_defaults_is_meeting_start_false_serializes() {
        let tap = PendingNotificationTap {
            action_id: "record".to_string(),
            meeting_title: None,
            platform: None,
            meeting_link: None,
            event_start_ms: None,
            is_meeting_start: false,
        };
        let json = serde_json::to_string(&tap).unwrap();
        assert!(json.contains("\"isMeetingStart\":false"));
        assert!(json.contains("\"eventStartMs\":null"));
    }
}
