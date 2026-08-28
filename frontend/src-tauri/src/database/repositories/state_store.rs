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
    /// The meeting row's `started_at` (RFC3339) — populated on the
    /// `capturing` transition (StateStore writes both together), `None` on
    /// every other transition. T6 anchors the duration rAF against this,
    /// not against `timestamp`; on late-arriving in-session transitions
    /// `timestamp` (event emit time) drifts from the true start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    /// RFC3339 emit time — event ordering only.
    pub timestamp: String,
}

/// Emitter trait so the StateStore can fire `session-transition` without
/// depending on a live `AppHandle` in tests. `AppHandle<R>` gets a blanket
/// impl below via `tauri::Emitter`; tests use `CapturingEmitter`.
pub trait TransitionEmitter: Send + Sync {
    fn emit_transition(&self, event: &SessionTransitionEvent);
}

impl<R: tauri::Runtime> TransitionEmitter for tauri::AppHandle<R> {
    /// A failed emit is logged but not surfaced up: the DB write already
    /// succeeded, and the frontend projection (T6 `RecordingStateContext`)
    /// primes itself on mount via
    /// `MeetingsRepository::get_current_live_meeting`, so a missed event
    /// self-heals on the next mount/refresh rather than leaving the UI stuck.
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
///
/// Note on the `=` in `meeting-start-t=0`: only used as a JSON string field
/// on the `session-transition` payload and as a DB column value — never
/// surfaces in URL/query context, so the character is safe.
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

    /// Reverse of `as_str` — used when a Tauri command receives the source
    /// as a JSON string from the frontend intent handoff (T10: iOS
    /// notification tap → useRecordingStart → recording_commands). Returns
    /// `None` for unknown slugs so the caller can fall back to `Manual`
    /// rather than error on drift.
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "ios-notification" => Some(IntentSource::IosNotification),
            "meeting-start-t=0" => Some(IntentSource::MeetingStartT0),
            "manual" => Some(IntentSource::Manual),
            _ => None,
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
    /// Write (or promote) a row to `state='intended'`.
    ///
    /// Idempotency rules for a supplied `meeting_id` (used by T11's t=0 timer
    /// which may fire alongside T10's notification tap):
    /// - Row missing → `TransitionError::NotFound`.
    /// - Row `state = 'intended'` and stored `intent_source` **matches**
    ///   `init.source` → no-op (no UPDATE, no re-emit). Downstream projections
    ///   see exactly one `session-transition` per row.
    /// - Row `state = 'intended'` and stored `intent_source` **differs** →
    ///   `TransitionError::DisallowedTransition`. Silent overwrite would
    ///   double-fire T4 `session_intended` for the same meeting.
    /// - Row `state IS NULL` (legacy pre-migration row) → populate and emit.
    /// - Any other state → `TransitionError::DisallowedTransition`.
    ///
    /// Returns the row id.
    pub async fn transition_to_intended<E: TransitionEmitter>(
        pool: &SqlitePool,
        emitter: &E,
        init: IntendedInit,
    ) -> Result<String, TransitionError> {
        let now = Utc::now();
        let now_rfc = now.to_rfc3339();

        let meeting_id = match init.meeting_id {
            Some(existing) => {
                // Read state AND intent_source in one shot to enforce
                // source-equality on the idempotent branch.
                let row: Option<(Option<String>, Option<String>)> =
                    sqlx::query_as("SELECT state, intent_source FROM meetings WHERE id = ?")
                        .bind(&existing)
                        .fetch_optional(pool)
                        .await?;
                let (current_state, current_source) = match row {
                    None => return Err(TransitionError::NotFound(existing)),
                    Some((state, source)) => (state, source),
                };
                match current_state.as_deref() {
                    Some("intended") => {
                        if current_source.as_deref() != Some(init.source.as_str()) {
                            return Err(TransitionError::DisallowedTransition {
                                meeting_id: existing,
                                current: Some(format!(
                                    "intended (source={})",
                                    current_source.as_deref().unwrap_or("<null>")
                                )),
                                attempted: "intended",
                            });
                        }
                        // Same-source promote — idempotent no-op. Return
                        // without touching the row or emitting.
                        debug!(
                            "state-store: {} already intended (source={}) — no-op",
                            existing,
                            init.source.as_str()
                        );
                        return Ok(existing);
                    }
                    None => {
                        // Legacy pre-migration row: populate.
                        let result = sqlx::query(
                            "UPDATE meetings SET state = 'intended', intent_source = ?, intent_at = ?, updated_at = ? WHERE id = ?",
                        )
                        .bind(init.source.as_str())
                        .bind(&now_rfc)
                        .bind(now)
                        .bind(&existing)
                        .execute(pool)
                        .await?;
                        if result.rows_affected() == 0 {
                            return Err(TransitionError::NotFound(existing));
                        }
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
            started_at: None,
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
        // The `capturing` event is the one downstream consumers (T6 rAF
        // duration tick, T9 Live Activity bloom) anchor to `started_at` —
        // pass the just-written value so late-arriving events don't drift
        // against event emit time.
        emit_ok(
            emitter,
            meeting_id,
            "capturing",
            None,
            None,
            Some(now_rfc.clone()),
            now_rfc,
        )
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
            emitter,
            meeting_id,
            "finalizing",
            None,
            Some(stage.as_str().into()),
            None,
            now_rfc,
        )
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
        emit_ok(emitter, meeting_id, "saved", None, None, None, now_rfc)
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
            emitter,
            meeting_id,
            "failed",
            Some(reason.to_string()),
            None,
            None,
            now_rfc,
        )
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
        emit_ok(emitter, meeting_id, "stopped", None, None, None, now_rfc)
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

fn emit_ok<E: TransitionEmitter>(
    emitter: &E,
    meeting_id: &str,
    state: &'static str,
    failure_reason: Option<String>,
    finalizing_stage: Option<String>,
    started_at: Option<String>,
    timestamp: String,
) -> Result<(), TransitionError> {
    let event = SessionTransitionEvent {
        meeting_id: meeting_id.to_string(),
        state: state.into(),
        intent_source: None,
        failure_reason,
        finalizing_stage,
        started_at,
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
        fn count(&self) -> usize {
            self.events.lock().unwrap().len()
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

    async fn intended_init(source: IntentSource) -> IntendedInit {
        IntendedInit {
            meeting_id: None,
            source,
            title: "t".into(),
            platform: None,
        }
    }

    /// Drives a fresh row into `target` state so table tests can attempt every
    /// (from_state, transition) pair from a known starting point.
    async fn make_row_in_state<E: TransitionEmitter>(
        pool: &SqlitePool,
        emitter: &E,
        target: &str,
    ) -> String {
        let id = StateStore::transition_to_intended(pool, emitter, intended_init(IntentSource::Manual).await)
            .await
            .unwrap();
        match target {
            "intended" => id,
            "capturing" => {
                StateStore::mark_capturing(pool, emitter, &id).await.unwrap();
                id
            }
            "finalizing" => {
                StateStore::mark_capturing(pool, emitter, &id).await.unwrap();
                StateStore::mark_finalizing(pool, emitter, &id, FinalizingStage::Stopping)
                    .await
                    .unwrap();
                id
            }
            "saved" => {
                StateStore::mark_capturing(pool, emitter, &id).await.unwrap();
                StateStore::mark_finalizing(pool, emitter, &id, FinalizingStage::Saving)
                    .await
                    .unwrap();
                StateStore::mark_saved(pool, emitter, &id).await.unwrap();
                id
            }
            "failed" => {
                StateStore::mark_failed(pool, emitter, &id, "unknown").await.unwrap();
                id
            }
            "stopped" => {
                StateStore::mark_capturing(pool, emitter, &id).await.unwrap();
                StateStore::mark_stopped(pool, emitter, &id).await.unwrap();
                id
            }
            other => panic!("unknown state {other}"),
        }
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
        assert!(events[0].started_at.is_none(), "intended has no started_at yet");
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

    /// Reviewer T6 blocker: the `capturing` event must carry `started_at`
    /// (populated by StateStore in the same write) so T6's rAF anchor is
    /// against the meeting-row start time, not against emit time.
    #[tokio::test]
    async fn capturing_event_carries_started_at_on_the_payload() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();
        let id = StateStore::transition_to_intended(&pool, &emitter, intended_init(IntentSource::Manual).await)
            .await
            .unwrap();
        StateStore::mark_capturing(&pool, &emitter, &id).await.unwrap();
        let events = emitter.events();
        let capturing_event = events
            .iter()
            .find(|e| e.state == "capturing")
            .expect("mark_capturing must emit a capturing event");
        assert!(
            capturing_event.started_at.is_some(),
            "capturing event must carry started_at so T6 anchors the duration tick to the real start"
        );
        // Row's `started_at` and the event's `started_at` must be the same
        // RFC3339 string — StateStore writes them together.
        let m = MeetingsRepository::get_meeting_metadata(&pool, &id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            capturing_event.started_at,
            m.started_at,
            "event.started_at must equal the meeting row's started_at"
        );
    }

    /// Non-capturing transitions must NOT populate started_at on the event —
    /// they don't touch the column, so a stale value on the payload would
    /// give downstream projections false anchor data.
    #[tokio::test]
    async fn non_capturing_events_omit_started_at() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();
        let id = StateStore::transition_to_intended(&pool, &emitter, intended_init(IntentSource::Manual).await)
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

        for event in emitter.events() {
            if event.state != "capturing" {
                assert!(
                    event.started_at.is_none(),
                    "{} event must not populate started_at ({event:?})",
                    event.state
                );
            }
        }
    }

    #[tokio::test]
    async fn capturing_to_failed_via_mic_lost() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();
        let id = StateStore::transition_to_intended(&pool, &emitter, intended_init(IntentSource::Manual).await)
            .await
            .unwrap();
        assert_eq!(emitter.count(), 1);
        StateStore::mark_capturing(&pool, &emitter, &id).await.unwrap();
        assert_eq!(emitter.count(), 2);
        StateStore::mark_failed(&pool, &emitter, &id, "mic_access_lost")
            .await
            .unwrap();
        assert_eq!(emitter.count(), 3, "exactly one event per successful transition");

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
        let id = StateStore::transition_to_intended(&pool, &emitter, intended_init(IntentSource::Manual).await)
            .await
            .unwrap();
        StateStore::mark_capturing(&pool, &emitter, &id).await.unwrap();
        let before = emitter.count();
        StateStore::mark_stopped(&pool, &emitter, &id).await.unwrap();
        assert_eq!(emitter.count(), before + 1, "exactly one event on mark_stopped");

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
        let id = StateStore::transition_to_intended(&pool, &emitter, intended_init(IntentSource::IosNotification).await)
            .await
            .unwrap();
        let before = emitter.count();
        StateStore::mark_failed(&pool, &emitter, &id, "mic_access_denied")
            .await
            .unwrap();
        assert_eq!(emitter.count(), before + 1, "exactly one event on mark_failed");
        assert_eq!(read_state(&pool, &id).await.as_deref(), Some("failed"));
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
        assert_eq!(emitter.count(), 1, "legacy-row promote emits exactly once");
    }

    // ---------------------------------------------------------------------
    // BLOCKER 1: source-check on the idempotent branch.
    // ---------------------------------------------------------------------

    #[tokio::test]
    async fn transition_to_intended_is_a_noop_when_same_source_promotes_existing_row() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();

        // First tap: fresh row.
        let id = StateStore::transition_to_intended(&pool, &emitter, intended_init(IntentSource::IosNotification).await)
            .await
            .unwrap();
        assert_eq!(emitter.count(), 1);

        // Same-source re-invocation with the id — must be a no-op (no UPDATE,
        // no re-emit). T4 must see exactly one session_intended per meeting.
        let id2 = StateStore::transition_to_intended(
            &pool,
            &emitter,
            IntendedInit {
                meeting_id: Some(id.clone()),
                source: IntentSource::IosNotification,
                title: "different-title-ignored".into(),
                platform: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(id2, id);
        assert_eq!(emitter.count(), 1, "same-source promote emits zero additional events");
    }

    #[tokio::test]
    async fn transition_to_intended_rejects_different_source_on_existing_intended_row() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();

        // T10 taps first: notification source.
        let id = StateStore::transition_to_intended(&pool, &emitter, intended_init(IntentSource::IosNotification).await)
            .await
            .unwrap();
        assert_eq!(emitter.count(), 1);
        let src_before: Option<String> = sqlx::query_as::<_, (Option<String>,)>(
            "SELECT intent_source FROM meetings WHERE id = ?",
        )
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap()
        .0;
        assert_eq!(src_before.as_deref(), Some("ios-notification"));

        // T11's t=0 timer races in with a different source — must be rejected.
        let err = StateStore::transition_to_intended(
            &pool,
            &emitter,
            IntendedInit {
                meeting_id: Some(id.clone()),
                source: IntentSource::MeetingStartT0,
                title: "t".into(),
                platform: None,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, TransitionError::DisallowedTransition { .. }));

        // Stored source is unchanged; no additional event emitted.
        let src_after: Option<String> = sqlx::query_as::<_, (Option<String>,)>(
            "SELECT intent_source FROM meetings WHERE id = ?",
        )
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap()
        .0;
        assert_eq!(src_after.as_deref(), Some("ios-notification"), "source not overwritten");
        assert_eq!(emitter.count(), 1, "no re-emit on rejected source mismatch");
    }

    // ---------------------------------------------------------------------
    // BLOCKER 2: NotFound guard for a nonexistent meeting_id.
    // ---------------------------------------------------------------------

    #[tokio::test]
    async fn transition_to_intended_with_missing_meeting_id_returns_not_found_no_emit() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();

        let err = StateStore::transition_to_intended(
            &pool,
            &emitter,
            IntendedInit {
                meeting_id: Some("does-not-exist".into()),
                source: IntentSource::Manual,
                title: "t".into(),
                platform: None,
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, TransitionError::NotFound(ref id) if id == "does-not-exist"),
            "expected NotFound for missing meeting_id, got {:?}",
            err
        );
        assert_eq!(emitter.count(), 0, "no phantom emit for missing row");
    }

    // ---------------------------------------------------------------------
    // BLOCKER 3: table-driven test — every (from_state, transition) pair.
    // ---------------------------------------------------------------------

    /// Attempt every transition from every state and assert the arch §1
    /// transition table exactly. On the disallowed rows this asserts that
    /// state is unchanged AND no event is emitted; on the allowed rows this
    /// asserts state moves and exactly one event fires.
    #[tokio::test]
    async fn transition_table_covers_every_pair() {
        // (from_state, transition_name, allowed)
        // Live states: intended, capturing, finalizing.
        // Terminal states: saved, failed, stopped.
        // Transitions: intended, capturing, finalizing, saved, failed, stopped.
        //
        // Allowed per arch §1:
        //   intended    → capturing, failed
        //   capturing   → finalizing, failed, stopped
        //   finalizing  → finalizing (stage refinement), saved, failed
        //   saved       → (none)
        //   failed      → (none)
        //   stopped     → (none)
        //
        // Not tested here: (missing → intended) covered by
        // `transition_to_intended_with_missing_meeting_id_returns_not_found_no_emit`
        // and (null-state → intended) covered by
        // `intended_promotes_existing_null_state_row`. Same-source idempotency
        // on `intended → intended` is a no-op, covered by
        // `transition_to_intended_is_a_noop_when_same_source_promotes_existing_row`.
        let cases: &[(&str, &str, bool)] = &[
            // From intended
            ("intended", "intended", false),   // different-source rejected; same-source is no-op (separate test)
            ("intended", "capturing", true),
            ("intended", "finalizing", false),
            ("intended", "saved", false),
            ("intended", "failed", true),
            ("intended", "stopped", false),
            // From capturing
            ("capturing", "intended", false),
            ("capturing", "capturing", false),
            ("capturing", "finalizing", true),
            ("capturing", "saved", false),
            ("capturing", "failed", true),
            ("capturing", "stopped", true),
            // From finalizing
            ("finalizing", "intended", false),
            ("finalizing", "capturing", false),
            ("finalizing", "finalizing", true), // stage refinement
            ("finalizing", "saved", true),
            ("finalizing", "failed", true),
            ("finalizing", "stopped", false),
            // From saved (terminal)
            ("saved", "intended", false),
            ("saved", "capturing", false),
            ("saved", "finalizing", false),
            ("saved", "saved", false),
            ("saved", "failed", false),
            ("saved", "stopped", false),
            // From failed (terminal)
            ("failed", "intended", false),
            ("failed", "capturing", false),
            ("failed", "finalizing", false),
            ("failed", "saved", false),
            ("failed", "failed", false),
            ("failed", "stopped", false),
            // From stopped (terminal)
            ("stopped", "intended", false),
            ("stopped", "capturing", false),
            ("stopped", "finalizing", false),
            ("stopped", "saved", false),
            ("stopped", "failed", false),
            ("stopped", "stopped", false),
        ];

        for (from, transition, allowed) in cases {
            let pool = test_pool().await;
            let emitter = CapturingEmitter::default();
            let id = make_row_in_state(&pool, &emitter, from).await;
            let events_before = emitter.count();
            let state_before = read_state(&pool, &id).await;

            let result: Result<(), TransitionError> = match *transition {
                "intended" => StateStore::transition_to_intended(
                    &pool,
                    &emitter,
                    IntendedInit {
                        meeting_id: Some(id.clone()),
                        // Different source than the one make_row_in_state used
                        // (`Manual`), so the intended→intended row exercises
                        // the source-mismatch rejection path — not the
                        // same-source no-op.
                        source: IntentSource::IosNotification,
                        title: "t".into(),
                        platform: None,
                    },
                )
                .await
                .map(|_| ()),
                "capturing" => StateStore::mark_capturing(&pool, &emitter, &id).await,
                "finalizing" => {
                    StateStore::mark_finalizing(&pool, &emitter, &id, FinalizingStage::Stopping)
                        .await
                }
                "saved" => StateStore::mark_saved(&pool, &emitter, &id).await,
                "failed" => StateStore::mark_failed(&pool, &emitter, &id, "unknown").await,
                "stopped" => StateStore::mark_stopped(&pool, &emitter, &id).await,
                other => panic!("unknown transition {other}"),
            };

            let state_after = read_state(&pool, &id).await;
            let events_after = emitter.count();

            if *allowed {
                assert!(
                    result.is_ok(),
                    "({from}, {transition}) should be ALLOWED but returned {:?}",
                    result
                );
                assert_eq!(
                    events_after,
                    events_before + 1,
                    "({from}, {transition}) allowed transition must emit exactly one event"
                );
                assert_ne!(
                    state_after, state_before,
                    "({from}, {transition}) allowed transition must change state \
                     (or refine stage — finalizing→finalizing is the only same-state exception)"
                );
            } else {
                let err = result.expect_err(&format!(
                    "({from}, {transition}) should be DISALLOWED but succeeded"
                ));
                assert!(
                    matches!(err, TransitionError::DisallowedTransition { .. }),
                    "({from}, {transition}) disallowed transition should return DisallowedTransition, got {:?}",
                    err
                );
                assert_eq!(
                    events_after, events_before,
                    "({from}, {transition}) disallowed transition must not emit"
                );
                assert_eq!(
                    state_after, state_before,
                    "({from}, {transition}) disallowed transition must not mutate state"
                );
            }
        }
    }

    /// Regression: `finalizing → finalizing` is the one allowed same-state
    /// transition (stage refinement). Asserted separately from the state-
    /// change check in the table test.
    #[tokio::test]
    async fn finalizing_to_finalizing_refines_stage() {
        let pool = test_pool().await;
        let emitter = CapturingEmitter::default();
        let id = make_row_in_state(&pool, &emitter, "finalizing").await;

        // finalizing → finalizing(processing) → finalizing(saving)
        StateStore::mark_finalizing(&pool, &emitter, &id, FinalizingStage::Processing)
            .await
            .unwrap();
        StateStore::mark_finalizing(&pool, &emitter, &id, FinalizingStage::Saving)
            .await
            .unwrap();

        let m = MeetingsRepository::get_meeting_metadata(&pool, &id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(m.finalizing_stage.as_deref(), Some("saving"));
        assert_eq!(m.state.as_deref(), Some("finalizing"));
    }

    #[test]
    fn intent_source_from_slug_roundtrip() {
        for source in [
            IntentSource::IosNotification,
            IntentSource::MeetingStartT0,
            IntentSource::Manual,
        ] {
            let slug = source.as_str();
            assert_eq!(IntentSource::from_slug(slug), Some(source));
        }
        assert_eq!(IntentSource::from_slug("some-typo"), None);
        assert_eq!(IntentSource::from_slug(""), None);
    }
}
