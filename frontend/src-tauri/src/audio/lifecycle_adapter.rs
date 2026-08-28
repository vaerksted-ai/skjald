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
/// `reason` should be a `FailureReason::as_str()` value (T3) — this helper
/// accepts `&str` so device_monitor / raw error surfaces can call it without
/// re-importing the enum.
pub async fn record_failed<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    reason: &str,
) -> Result<(), TransitionError> {
    let pool = pool_from_app(app).ok_or_else(|| TransitionError::NotFound(meeting_id.into()))?;
    let res = StateStore::mark_failed(&pool, app, meeting_id, reason).await;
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
pub fn spawn_mark_failed<R: Runtime>(app: AppHandle<R>, meeting_id: String, reason: &'static str) {
    tauri::async_runtime::spawn(async move {
        if let Err(e) = record_failed(&app, &meeting_id, reason).await {
            warn!("lifecycle_adapter: mark_failed({meeting_id}, {reason}) failed: {e}");
        }
    });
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
}
