//! Sole writer of session-recording lifecycle state on the `meetings` row.
//!
//! Load-bearing invariant (arch spec §6): every mutation to `state`,
//! `intent_source`, `intent_at`, `failure_reason`, `finalizing_stage`,
//! `started_at`, and `ended_at` for lifecycle-tracked meetings goes through
//! this module. Every other module (capture pipeline, intent handlers, tray,
//! frontend context) is a projection consumer of the `session-transition`
//! Tauri event this module emits.
//!
//! If a new legitimate write site emerges, add a method here — never bypass.

use crate::database::models::MeetingModel;
use crate::database::repositories::meeting::MeetingsRepository;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::{Error as SqlxError, SqlitePool};
use tracing::{debug, error};
use uuid::Uuid;

/// Payload of the `session-transition` Tauri event. Frozen contract for
/// downstream projection consumers (T4 analytics, T6 frontend context,
/// T7 tray, T9 iOS Live Activity).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionTransitionEvent {
    pub meeting_id: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intent_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finalizing_stage: Option<String>,
    /// RFC3339
    pub timestamp: String,
}

/// Emitter trait so the StateStore can fire `session-transition` without
/// depending on a live `AppHandle` in tests. `AppHandle<R>` gets a blanket
/// impl below via `tauri::Emitter`; tests use `CapturingEmitter`.
pub trait TransitionEmitter: Send + Sync {
    fn emit_transition(&self, event: &SessionTransitionEvent);
}

impl<R: tauri::Runtime> TransitionEmitter for tauri::AppHandle<R> {
    fn emit_transition(&self, event: &SessionTransitionEvent) {
        if let Err(err) = tauri::Emitter::emit(self, "session-transition", event) {
            error!(
                "session-transition emit failed for meeting {} → {}: {}",
                event.meeting_id, event.state, err
            );
        }
    }
}

/// Which caller populated the intent row. Serialised value is the exact
/// string stored in `meetings.intent_source`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntentSource {
    IosNotification,
    MeetingStartT0,
    Manual,
}

impl IntentSource {
    pub fn as_str(self) -> &'static str {
        match self {
            IntentSource::IosNotification => "ios-notification",
            IntentSource::MeetingStartT0 => "meeting-start-t=0",
            IntentSource::Manual => "manual",
        }
    }
}

/// Sub-stage inside `finalizing`. Preserves today's frontend
/// STOPPING/PROCESSING/SAVING sequencing without exposing a top-level state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalizingStage {
    Stopping,
    Processing,
    Saving,
}

impl FinalizingStage {
    pub fn as_str(self) -> &'static str {
        match self {
            FinalizingStage::Stopping => "stopping",
            FinalizingStage::Processing => "processing",
            FinalizingStage::Saving => "saving",
        }
    }
}

/// Errors surfaced by `StateStore` transitions. Disallowed transitions never
/// silently succeed — arch spec §1 transition table is authoritative.
#[derive(Debug, thiserror::Error)]
pub enum TransitionError {
    #[error("meeting {0} not found")]
    NotFound(String),
    #[error("meeting {meeting_id} in state {current:?} cannot transition to {attempted}")]
    DisallowedTransition {
        meeting_id: String,
        current: Option<String>,
        attempted: &'static str,
    },
    #[error("database error: {0}")]
    Db(#[from] SqlxError),
}

/// Options for `transition_to_intended`. Kept as a struct rather than seven
/// positional params so intent handlers (T10 iOS notification, T11 t=0 timer)
/// can build them declaratively.
#[derive(Debug, Clone)]
pub struct IntendedInit {
    /// Reuse an existing meeting id (e.g. a t=0 timer promoting a row the
    /// 15-min reminder wrote), or `None` to mint a fresh v4 UUID.
    pub meeting_id: Option<String>,
    pub source: IntentSource,
    pub title: String,
    pub platform: Option<String>,
}

pub struct StateStore;

impl StateStore {
    /// Write (or promote) a row to `state='intended'`. Idempotent when a
    /// row for `meeting_id` already exists in `intended` for the same source —
    /// used by T11's t=0 timer which may fire alongside T10's notification tap.
    /// Returns the row id.
    pub async fn transition_to_intended<E: TransitionEmitter>(
        pool: &SqlitePool,
        emitter: &E,
        init: IntendedInit,
    ) -> Result<String, TransitionError> {
        let now = Utc::now();
        let now_rfc = now.to_rfc3339();

        // If a row exists, promote in-place; else create a fresh row.
        let meeting_id = match init.meeting_id {
            Some(existing) => {
                let current =
                    MeetingsRepository::get_lifecycle_state(pool, &existing).await?;
                match current.as_deref() {
                    // Already intended for the same reason — no-op emit-once for consumers.
                    Some("intended") | None => {
                        // NULL state on an existing row (pre-migration): populate.
                        sqlx::query(
                            "UPDATE meetings SET state = 'intended', intent_source = ?, intent_at = ? WHERE id = ?",
                        )
                        .bind(init.source.as_str())
                        .bind(&now_rfc)
                        .bind(&existing)
                        .execute(pool)
                        .await?;
                        existing
                    }
                    Some(other) => {
                        return Err(TransitionError::DisallowedTransition {
                            meeting_id: existing,
                            current: Some(other.to_string()),
                            attempted: "intended",
                        });
                    }
                }
            }
            None => {
                let id = Uuid::new_v4().to_string();
                sqlx::query(
                    "INSERT INTO meetings (id, title, created_at, updated_at, platform, diarization_status, state, intent_source, intent_at) \
                     VALUES (?, ?, ?, ?, ?, 'pending', 'intended', ?, ?)",
                )
                .bind(&id)
                .bind(&init.title)
                .bind(now)
                .bind(now)
                .bind(&init.platform)
                .bind(init.source.as_str())
                .bind(&now_rfc)
                .execute(pool)
                .await?;
                id
            }
        };

        let event = SessionTransitionEvent {
            meeting_id: meeting_id.clone(),
            state: "intended".into(),
            intent_source: Some(init.source.as_str().into()),
            failure_reason: None,
            finalizing_stage: None,
            timestamp: now_rfc,
        };
        debug!(
            "state-store: {} → intended (source={})",
            meeting_id,
            init.source.as_str()
        );
        emitter.emit_transition(&event);
        Ok(meeting_id)
    }

    pub async fn mark_capturing<E: TransitionEmitter>(
        pool: &SqlitePool,
        emitter: &E,
        meeting_id: &str,
    ) -> Result<(), TransitionError> {
        let current = current_state(pool, meeting_id).await?;
        if current.as_deref() != Some("intended") {
            return Err(TransitionError::DisallowedTransition {
                meeting_id: meeting_id.to_string(),
                current,
                attempted: "capturing",
            });
        }
        let now = Utc::now();
        let now_rfc = now.to_rfc3339();
        sqlx::query(
            "UPDATE meetings SET state = 'capturing', started_at = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&now_rfc)
        .bind(now)
        .bind(meeting_id)
        .execute(pool)
        .await?;
        emit_ok(pool, emitter, meeting_id, "capturing", None, None, now_rfc).await
    }

    pub async fn mark_finalizing<E: TransitionEmitter>(
        pool: &SqlitePool,
        emitter: &E,
        meeting_id: &str,
        stage: FinalizingStage,
    ) -> Result<(), TransitionError> {
        let current = current_state(pool, meeting_id).await?;
        // Allowed sources: capturing → finalizing, and finalizing → finalizing
        // (stage refinements: stopping → processing → saving).
        match current.as_deref() {
            Some("capturing") | Some("finalizing") => {}
            _ => {
                return Err(TransitionError::DisallowedTransition {
                    meeting_id: meeting_id.to_string(),
                    current,
                    attempted: "finalizing",
                });
            }
        }
        let now = Utc::now();
        let now_rfc = now.to_rfc3339();
        sqlx::query(
            "UPDATE meetings SET state = 'finalizing', finalizing_stage = ?, updated_at = ? WHERE id = ?",
        )
        .bind(stage.as_str())
        .bind(now)
        .bind(meeting_id)
        .execute(pool)
        .await?;
        emit_ok(
            pool,
            emitter,
            meeting_id,
            "finalizing",
            None,
            Some(stage.as_str().into()),
            now_rfc,
        )
        .await
    }

    pub async fn mark_saved<E: TransitionEmitter>(
        pool: &SqlitePool,
        emitter: &E,
        meeting_id: &str,
    ) -> Result<(), TransitionError> {
        let current = current_state(pool, meeting_id).await?;
        if current.as_deref() != Some("finalizing") {
            return Err(TransitionError::DisallowedTransition {
                meeting_id: meeting_id.to_string(),
                current,
                attempted: "saved",
            });
        }
        let now = Utc::now();
        let now_rfc = now.to_rfc3339();
        sqlx::query(
            "UPDATE meetings SET state = 'saved', ended_at = ?, finalizing_stage = NULL, updated_at = ? WHERE id = ?",
        )
        .bind(&now_rfc)
        .bind(now)
        .bind(meeting_id)
        .execute(pool)
        .await?;
        emit_ok(pool, emitter, meeting_id, "saved", None, None, now_rfc).await
    }

    pub async fn mark_failed<E: TransitionEmitter>(
        pool: &SqlitePool,
        emitter: &E,
        meeting_id: &str,
        reason: &str,
    ) -> Result<(), TransitionError> {
        let current = current_state(pool, meeting_id).await?;
        // Allowed from intended/capturing/finalizing per arch spec §1.
        match current.as_deref() {
            Some("intended") | Some("capturing") | Some("finalizing") => {}
            _ => {
                return Err(TransitionError::DisallowedTransition {
                    meeting_id: meeting_id.to_string(),
                    current,
                    attempted: "failed",
                });
            }
        }
        let now = Utc::now();
        let now_rfc = now.to_rfc3339();
        sqlx::query(
            "UPDATE meetings SET state = 'failed', ended_at = ?, failure_reason = ?, finalizing_stage = NULL, updated_at = ? WHERE id = ?",
        )
        .bind(&now_rfc)
        .bind(reason)
        .bind(now)
        .bind(meeting_id)
        .execute(pool)
        .await?;
        emit_ok(
            pool,
            emitter,
            meeting_id,
            "failed",
            Some(reason.to_string()),
            None,
            now_rfc,
        )
        .await
    }

    pub async fn mark_stopped<E: TransitionEmitter>(
        pool: &SqlitePool,
        emitter: &E,
        meeting_id: &str,
    ) -> Result<(), TransitionError> {
        let current = current_state(pool, meeting_id).await?;
        if current.as_deref() != Some("capturing") {
            return Err(TransitionError::DisallowedTransition {
                meeting_id: meeting_id.to_string(),
                current,
                attempted: "stopped",
            });
        }
        let now = Utc::now();
        let now_rfc = now.to_rfc3339();
        sqlx::query(
            "UPDATE meetings SET state = 'stopped', ended_at = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&now_rfc)
        .bind(now)
        .bind(meeting_id)
        .execute(pool)
        .await?;
        emit_ok(pool, emitter, meeting_id, "stopped", None, None, now_rfc).await
    }
}

async fn current_state(pool: &SqlitePool, meeting_id: &str) -> Result<Option<String>, SqlxError> {
    let row: Option<(Option<String>,)> =
        sqlx::query_as("SELECT state FROM meetings WHERE id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await?;
    match row {
        None => Err(SqlxError::RowNotFound),
        Some((state,)) => Ok(state),
    }
}

async fn emit_ok<E: TransitionEmitter>(
    _pool: &SqlitePool,
    emitter: &E,
    meeting_id: &str,
    state: &'static str,
    failure_reason: Option<String>,
    finalizing_stage: Option<String>,
    timestamp: String,
) -> Result<(), TransitionError> {
    let event = SessionTransitionEvent {
        meeting_id: meeting_id.to_string(),
        state: state.into(),
        intent_source: None,
        failure_reason,
        finalizing_stage,
        timestamp,
    };
    debug!("state-store: {} → {}", meeting_id, state);
    emitter.emit_transition(&event);
    Ok(())
}

/// Look up the meeting row for consumers that need the fresh values after a
/// transition (e.g. T4 analytics reading `intent_at` to compute latency).
/// Reader-only.
pub async fn read_meeting_snapshot(
    pool: &SqlitePool,
    meeting_id: &str,
) -> Result<Option<MeetingModel>, SqlxError> {
    MeetingsRepository::get_meeting_metadata(pool, meeting_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use std::sync::Mutex;

    #[derive(Default)]
    struct CapturingEmitter {
        events: Mutex<Vec<SessionTransitionEvent>>,
    }
    impl CapturingEmitter {
        fn events(&self) -> Vec<SessionTransitionEvent> {
            self.events.lock().unwrap().clone()
        }
    }
    impl TransitionEmitter for CapturingEmitter {
        fn emit_transition(&self, event: &SessionTransitionEvent) {
            self.events.lock().unwrap().push(event.clone());
        }
    }

    async fn read_state(pool: &SqlitePool, id: &str) -> Option<String> {
        MeetingsRepository::get_lifecycle_state(pool, id).await.unwrap()
    }

    #[tokio::test]
    async fn transition_to_intended_mints_id_and_emits_once() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();

        let id = StateStore::transition_to_intended(
            &pool,
            &emitter,
            IntendedInit {
                meeting_id: None,
                source: IntentSource::Manual,
                title: "Weekly sync".into(),
                platform: Some("zoom".into()),
            },
        )
        .await
        .unwrap();

        assert!(!id.is_empty());
        assert_eq!(read_state(&pool, &id).await.as_deref(), Some("intended"));
        let events = emitter.events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].state, "intended");
        assert_eq!(events[0].intent_source.as_deref(), Some("manual"));
        assert_eq!(events[0].meeting_id, id);
    }

    #[tokio::test]
    async fn happy_path_intended_to_capturing_to_finalizing_to_saved() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();

        let id = StateStore::transition_to_intended(
            &pool,
            &emitter,
            IntendedInit {
                meeting_id: None,
                source: IntentSource::IosNotification,
                title: "t".into(),
                platform: None,
            },
        )
        .await
        .unwrap();
        StateStore::mark_capturing(&pool, &emitter, &id).await.unwrap();
        StateStore::mark_finalizing(&pool, &emitter, &id, FinalizingStage::Stopping)
            .await
            .unwrap();
        StateStore::mark_finalizing(&pool, &emitter, &id, FinalizingStage::Saving)
            .await
            .unwrap();
        StateStore::mark_saved(&pool, &emitter, &id).await.unwrap();

        assert_eq!(read_state(&pool, &id).await.as_deref(), Some("saved"));

        // Row should have started_at (from capturing), ended_at (from saved),
        // finalizing_stage cleared, and intent_at set.
        let m = MeetingsRepository::get_meeting_metadata(&pool, &id)
            .await
            .unwrap()
            .unwrap();
        assert!(m.started_at.is_some(), "capturing populates started_at");
        assert!(m.ended_at.is_some(), "saved populates ended_at");
        assert!(m.finalizing_stage.is_none(), "terminal clears finalizing_stage");
        assert!(m.intent_at.is_some(), "intent_at populated at intended");

        // Emit-once per successful transition (5 events for 5 transitions).
        assert_eq!(emitter.events().len(), 5);
    }

    #[tokio::test]
    async fn capturing_to_failed_via_mic_lost() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();
        let id = StateStore::transition_to_intended(
            &pool,
            &emitter,
            IntendedInit {
                meeting_id: None,
                source: IntentSource::Manual,
                title: "t".into(),
                platform: None,
            },
        )
        .await
        .unwrap();
        StateStore::mark_capturing(&pool, &emitter, &id).await.unwrap();
        StateStore::mark_failed(&pool, &emitter, &id, "mic_access_lost")
            .await
            .unwrap();

        assert_eq!(read_state(&pool, &id).await.as_deref(), Some("failed"));
        let m = MeetingsRepository::get_meeting_metadata(&pool, &id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(m.failure_reason.as_deref(), Some("mic_access_lost"));
        assert!(m.ended_at.is_some());
    }

    #[tokio::test]
    async fn capturing_to_stopped_marks_terminal() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();
        let id = StateStore::transition_to_intended(
            &pool,
            &emitter,
            IntendedInit {
                meeting_id: None,
                source: IntentSource::Manual,
                title: "t".into(),
                platform: None,
            },
        )
        .await
        .unwrap();
        StateStore::mark_capturing(&pool, &emitter, &id).await.unwrap();
        StateStore::mark_stopped(&pool, &emitter, &id).await.unwrap();

        assert_eq!(read_state(&pool, &id).await.as_deref(), Some("stopped"));
        let m = MeetingsRepository::get_meeting_metadata(&pool, &id)
            .await
            .unwrap()
            .unwrap();
        // stopped is a user-initiated abort with no failure — no failure_reason.
        assert!(m.failure_reason.is_none());
    }

    #[tokio::test]
    async fn intended_to_failed_covers_mic_denied() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();
        let id = StateStore::transition_to_intended(
            &pool,
            &emitter,
            IntendedInit {
                meeting_id: None,
                source: IntentSource::IosNotification,
                title: "t".into(),
                platform: None,
            },
        )
        .await
        .unwrap();
        StateStore::mark_failed(&pool, &emitter, &id, "mic_access_denied")
            .await
            .unwrap();

        assert_eq!(read_state(&pool, &id).await.as_deref(), Some("failed"));
    }

    #[tokio::test]
    async fn disallowed_transitions_return_err_and_leave_row_unchanged() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();

        // saved from intended is disallowed (must go through finalizing).
        let id = StateStore::transition_to_intended(
            &pool,
            &emitter,
            IntendedInit {
                meeting_id: None,
                source: IntentSource::Manual,
                title: "t".into(),
                platform: None,
            },
        )
        .await
        .unwrap();
        let before_events = emitter.events().len();

        let err = StateStore::mark_saved(&pool, &emitter, &id).await.unwrap_err();
        assert!(matches!(err, TransitionError::DisallowedTransition { .. }));
        // State unchanged; no event emitted.
        assert_eq!(read_state(&pool, &id).await.as_deref(), Some("intended"));
        assert_eq!(emitter.events().len(), before_events);

        // Also: capturing from a terminal state is disallowed.
        StateStore::mark_capturing(&pool, &emitter, &id).await.unwrap();
        StateStore::mark_finalizing(&pool, &emitter, &id, FinalizingStage::Saving)
            .await
            .unwrap();
        StateStore::mark_saved(&pool, &emitter, &id).await.unwrap();
        let after_terminal = read_state(&pool, &id).await;
        let err = StateStore::mark_capturing(&pool, &emitter, &id).await.unwrap_err();
        assert!(matches!(err, TransitionError::DisallowedTransition { .. }));
        assert_eq!(read_state(&pool, &id).await, after_terminal);
    }

    #[tokio::test]
    async fn intended_promotes_existing_null_state_row() {
        // Scenario: pre-existing row (backfill left state NULL) gets promoted
        // by an intent handler — should populate state=intended without erroring.
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, diarization_status) VALUES ('legacy-1', 't', ?, ?, 'pending')",
        )
        .bind(chrono::Utc::now())
        .bind(chrono::Utc::now())
        .execute(&pool)
        .await
        .unwrap();

        let id = StateStore::transition_to_intended(
            &pool,
            &emitter,
            IntendedInit {
                meeting_id: Some("legacy-1".into()),
                source: IntentSource::MeetingStartT0,
                title: "t".into(),
                platform: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(id, "legacy-1");
        assert_eq!(read_state(&pool, "legacy-1").await.as_deref(), Some("intended"));
    }
}
