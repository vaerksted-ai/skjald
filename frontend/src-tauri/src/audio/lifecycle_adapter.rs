//! Bridge between the recording command layer and `StateStore` (the sole
//! writer of lifecycle state, per arch spec §6).
//!
//! Rationale for a thin adapter rather than inlining `StateStore` calls at
//! every recording site: the command layer already holds a `tauri::AppHandle`
//! and can reach both the `SqlitePool` (via `AppState`) and the emitter (via
//! the handle itself). Centralising the "resolve pool + emit" glue here keeps
//! the sole-writer invariant tractable to audit — every call goes through
//! one of these six helpers.
//!
//! The `CURRENT_LIFECYCLE_ID` global is where an in-flight recording's
//! meeting id lives so the device-disconnect loop (which does not sit on the
//! command call stack) can find the row to `mark_failed` when the mic drops.
//! Cleared unconditionally at every terminal transition.
//!
//! **Single-recording assumption.** `CURRENT_LIFECYCLE_ID` is a
//! `Mutex<Option<String>>` — last-writer-wins. This matches today's product:
//! `RECORDING_MANAGER` is also a single `Mutex<Option<_>>` and the UI
//! disables Record while a session is live, so two concurrent sessions can't
//! exist. If parallel recordings ever land (per-window, per-tab), this
//! global needs to be keyed by session id. Enforced at compile time by
//! keeping this module the only writer.

use crate::audio::failure_reason::FailureReason;
use crate::database::repositories::state_store::{
    FinalizingStage, IntendedInit, IntentSource, StateStore, TransitionError,
};
use crate::state::AppState;
use sqlx::SqlitePool;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, Runtime};
use tracing::{debug, warn};

static CURRENT_LIFECYCLE_ID: Mutex<Option<String>> = Mutex::new(None);

/// Returns the meeting id of the currently in-flight recording, or `None` if
/// no recording is active. Consumers that need to `mark_failed` from a
/// non-command context (device_monitor loop, forced terminate, background
/// task) should read this rather than plumbing the id through their own
/// state.
pub fn current_lifecycle_id() -> Option<String> {
    CURRENT_LIFECYCLE_ID.lock().ok().and_then(|g| g.clone())
}

fn set_current_lifecycle_id(id: Option<String>) {
    if let Ok(mut g) = CURRENT_LIFECYCLE_ID.lock() {
        *g = id;
    }
}

fn pool_from_app<R: Runtime>(app: &AppHandle<R>) -> Option<SqlitePool> {
    app.try_state::<AppState>()
        .map(|s| s.db_manager.pool().clone())
}

/// Create (or promote) an `intended` row and remember its id as the
/// currently in-flight lifecycle. Returns the meeting id.
///
/// `existing_meeting_id` is `Some` when the caller has already reserved a
/// row (e.g. iOS notification-action handler wrote it synchronously in T10;
/// desktop start-recording passes `None` and mints a fresh id here).
pub async fn record_start_intent<R: Runtime>(
    app: &AppHandle<R>,
    source: IntentSource,
    title: String,
    platform: Option<String>,
    existing_meeting_id: Option<String>,
) -> Result<String, TransitionError> {
    let pool = pool_from_app(app).ok_or_else(|| TransitionError::NotFound("<no-app-state>".into()))?;
    let id = StateStore::transition_to_intended(
        &pool,
        app,
        IntendedInit {
            meeting_id: existing_meeting_id,
            source,
            title,
            platform,
        },
    )
    .await?;
    set_current_lifecycle_id(Some(id.clone()));
    debug!("lifecycle_adapter: intended → {id}");
    Ok(id)
}

/// Transition `intended → capturing` for the given meeting id. Populates
/// `started_at` at the StateStore layer.
pub async fn record_capturing<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
) -> Result<(), TransitionError> {
    let pool = pool_from_app(app).ok_or_else(|| TransitionError::NotFound(meeting_id.into()))?;
    StateStore::mark_capturing(&pool, app, meeting_id).await
}

/// Transition to `finalizing(stage)`. Stage sequencing mirrors today's
/// STOPPING → PROCESSING → SAVING order — call this each time the stop
/// pipeline advances.
pub async fn record_finalizing<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    stage: FinalizingStage,
) -> Result<(), TransitionError> {
    let pool = pool_from_app(app).ok_or_else(|| TransitionError::NotFound(meeting_id.into()))?;
    StateStore::mark_finalizing(&pool, app, meeting_id, stage).await
}

/// Transition to `saved` and clear the in-flight lifecycle marker.
pub async fn record_saved<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
) -> Result<(), TransitionError> {
    let pool = pool_from_app(app).ok_or_else(|| TransitionError::NotFound(meeting_id.into()))?;
    let res = StateStore::mark_saved(&pool, app, meeting_id).await;
    // Clear even on error — the recording is done from the app's POV; leaving
    // a stale id would let a later `mark_failed` write to the wrong row.
    set_current_lifecycle_id(None);
    res
}

/// Transition to `failed(reason)` and clear the in-flight lifecycle marker.
///
/// Takes `FailureReason` by value so hard-coded `"unknown"` string literals
/// stop type-checking at every call site — the enum is the single source of
/// truth per arch §4 (T3), and any new failure surface has to extend the
/// enum before it can be recorded.
pub async fn record_failed<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    reason: FailureReason,
) -> Result<(), TransitionError> {
    let pool = pool_from_app(app).ok_or_else(|| TransitionError::NotFound(meeting_id.into()))?;
    let res = StateStore::mark_failed(&pool, app, meeting_id, reason.as_str()).await;
    set_current_lifecycle_id(None);
    res
}

/// Transition to `stopped` (clean user abort with no failure) and clear the
/// in-flight lifecycle marker.
pub async fn record_stopped<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
) -> Result<(), TransitionError> {
    let pool = pool_from_app(app).ok_or_else(|| TransitionError::NotFound(meeting_id.into()))?;
    let res = StateStore::mark_stopped(&pool, app, meeting_id).await;
    set_current_lifecycle_id(None);
    res
}

/// Fire-and-forget wrapper around `record_failed` for call sites that only
/// have `&AppHandle` and don't want to propagate a `Result` (device_monitor
/// disconnect loop, panic-recovery paths). Logs on error but never returns.
pub fn spawn_mark_failed<R: Runtime>(app: AppHandle<R>, meeting_id: String, reason: FailureReason) {
    tauri::async_runtime::spawn(async move {
        if let Err(e) = record_failed(&app, &meeting_id, reason).await {
            warn!(
                "lifecycle_adapter: mark_failed({meeting_id}, {}) failed: {e}",
                reason.as_str()
            );
        }
    });
}

/// RAII scope-guard for the stop pipeline: if the stop path exits before
/// `mark_saved` (any `?` early return, panic-unwind), the guard fires
/// `spawn_mark_failed` on drop so the row never gets stuck in `finalizing`.
/// Terminal-once is the acceptance criterion — every row eventually reaches
/// exactly one terminal state.
///
/// Usage:
/// ```ignore
/// let mut guard = StopTerminalGuard::arm(app.clone(), mid.clone(), FailureReason::TranscriptionPipelineError);
/// // ... stop pipeline with `?` early returns ...
/// guard.saved(); // dismiss guard once mark_saved succeeds
/// ```
///
/// Drop can't `await`, so the guard uses `spawn_mark_failed` — the mark_failed
/// itself is fire-and-forget onto the runtime. That's fine here: by the time
/// we're dropping, `stop_recording` has already returned (or is unwinding),
/// so we don't have a caller to propagate a `Result` back to.
pub struct StopTerminalGuard<R: Runtime> {
    app: Option<AppHandle<R>>,
    meeting_id: Option<String>,
    reason: FailureReason,
    dismissed: bool,
}

impl<R: Runtime> StopTerminalGuard<R> {
    pub fn arm(app: AppHandle<R>, meeting_id: String, reason: FailureReason) -> Self {
        Self {
            app: Some(app),
            meeting_id: Some(meeting_id),
            reason,
            dismissed: false,
        }
    }

    /// Dismiss the guard — call after `mark_saved` (or any explicit terminal)
    /// so drop doesn't fire an extra `mark_failed`.
    pub fn saved(&mut self) {
        self.dismissed = true;
    }
}

impl<R: Runtime> Drop for StopTerminalGuard<R> {
    fn drop(&mut self) {
        if !self.dismissed {
            if let (Some(app), Some(mid)) = (self.app.take(), self.meeting_id.take()) {
                warn!(
                    "lifecycle: stop pipeline exited before mark_saved for {mid} — dispatching mark_failed({})",
                    self.reason.as_str()
                );
                spawn_mark_failed(app, mid, self.reason);
            }
        }
    }
}

/// Best-effort classifier for the raw `anyhow::Error` surface coming out of
/// `RecordingManager::start_recording`. The underlying capture stack isn't
/// typed, so we substring-match on the error text (rendered by `Display`) —
/// same pattern the tray + toast layers already rely on today. Order
/// matters: check the more-specific patterns first.
///
/// Lives here rather than on `FailureReason` itself because the enum is a
/// shared type; classification is a T5-owned adapter concern that can be
/// tightened without touching the frozen contract.
pub fn classify_start_recording_error(err_text: &str) -> FailureReason {
    let lower = err_text.to_lowercase();
    if lower.contains("permission")
        || lower.contains("not authorized")
        || lower.contains("access denied")
        || lower.contains("denied by user")
    {
        FailureReason::MicAccessDenied
    } else if lower.contains("device not found")
        || lower.contains("no such device")
        || lower.contains("device unavailable")
        || lower.contains("no default input")
    {
        FailureReason::MicAccessLost
    } else if lower.contains("no space")
        || lower.contains("disk full")
        || lower.contains("out of space")
    {
        FailureReason::DiskFull
    } else {
        FailureReason::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_lifecycle_id_starts_none() {
        // In isolation — other tests may set the global, so this only asserts
        // the accessor returns whatever's stored without panic.
        let _ = current_lifecycle_id();
    }

    #[test]
    fn set_and_read_lifecycle_id_roundtrips() {
        set_current_lifecycle_id(Some("m-42".into()));
        assert_eq!(current_lifecycle_id().as_deref(), Some("m-42"));
        set_current_lifecycle_id(None);
        assert_eq!(current_lifecycle_id(), None);
    }

    #[test]
    fn classify_permission_denied_variants() {
        assert_eq!(
            classify_start_recording_error("Permission denied to access microphone"),
            FailureReason::MicAccessDenied
        );
        assert_eq!(
            classify_start_recording_error("Not authorized: kAudioObjectPropertyClass"),
            FailureReason::MicAccessDenied
        );
        assert_eq!(
            classify_start_recording_error("Access denied by user"),
            FailureReason::MicAccessDenied
        );
    }

    #[test]
    fn classify_device_missing_variants() {
        assert_eq!(
            classify_start_recording_error("Device not found: default input"),
            FailureReason::MicAccessLost
        );
        assert_eq!(
            classify_start_recording_error("No such device"),
            FailureReason::MicAccessLost
        );
        assert_eq!(
            classify_start_recording_error("No default input available"),
            FailureReason::MicAccessLost
        );
    }

    #[test]
    fn classify_disk_full_variants() {
        assert_eq!(
            classify_start_recording_error("No space left on device"),
            FailureReason::DiskFull
        );
        assert_eq!(
            classify_start_recording_error("Disk full: cannot write recording"),
            FailureReason::DiskFull
        );
    }

    #[test]
    fn classify_falls_back_to_unknown_on_unmatched_error() {
        assert_eq!(
            classify_start_recording_error("Some novel error mode we haven't seen"),
            FailureReason::Unknown
        );
        assert_eq!(classify_start_recording_error(""), FailureReason::Unknown);
    }
}
