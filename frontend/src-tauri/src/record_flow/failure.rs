//! Why the live transcriber stopped early.
//!
//! The transcription worker knows nothing about meetings (the meeting row is
//! created when the recording is saved), so failures are parked in a process
//! wide slot while a recording runs. [`persist_pending`] moves the slot into
//! `meetings.transcription_error` when the recording is saved, and the next
//! recording start clears it. The first failure is kept: later ones are usually
//! consequences of it.

use once_cell::sync::Lazy;
use sqlx::SqlitePool;
use std::sync::Mutex;

static PENDING: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));

/// Longest engine error kept in the reason; engine errors can be verbose.
const MAX_DETAIL_CHARS: usize = 200;

/// Clears the slot. Called when a new live transcription session starts.
pub fn reset() {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = None;
    }
}

/// Parks a reason. Keeps the first one of a session.
pub fn record(reason: String) {
    if let Ok(mut slot) = PENDING.lock() {
        if slot.is_none() {
            *slot = Some(reason);
        }
    }
}

/// Takes the parked reason, leaving the slot empty.
pub fn take() -> Option<String> {
    PENDING.lock().ok().and_then(|mut slot| slot.take())
}

fn trimmed_detail(detail: &str) -> String {
    let detail = detail.trim();
    if detail.chars().count() <= MAX_DETAIL_CHARS {
        return detail.to_string();
    }
    let cut: String = detail.chars().take(MAX_DETAIL_CHARS).collect();
    format!("{}…", cut.trim_end())
}

pub fn engine_failed_reason(detail: &str) -> String {
    format!("The transcriber stopped with an error: {}", trimmed_detail(detail))
}

pub fn engine_unavailable_reason(detail: &str) -> String {
    format!("The transcriber could not be started: {}", trimmed_detail(detail))
}

pub fn drain_stalled_reason() -> String {
    "The transcriber stopped responding when the recording ended, so the rest was skipped to save the session."
        .to_string()
}

/// Stored when a Stop came while the app was in the background (iOS refuses GPU work then):
/// the audio is kept and transcribing waits for the app to be opened. Not a failure; the
/// Processing screen recognises it (`is_deferred`) and transcribes the rest by itself.
pub const DEFERRED_REASON: &str = "The recording ended while the app was in the background, so transcribing waits until the app is open.";

pub fn is_deferred(reason: Option<&str>) -> bool {
    reason.map(str::trim) == Some(DEFERRED_REASON)
}

/// True for a reason that is not a fault in the transcriber: work put off, a take recovered
/// without its live lines, or audio that simply was not reached before the app was stopped.
/// The Processing screen transcribes the rest of these by itself instead of reporting a
/// failure. An engine error is deliberately not included, so a broken engine is not retried
/// silently forever.
pub fn is_resumable(reason: Option<&str>) -> bool {
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());
    match reason {
        None => true,
        Some(r) => {
            r == DEFERRED_REASON
                || r == crate::record_flow::partial::GENERIC_FAILURE_REASON
                || r == drain_stalled_reason()
                || r.ends_with("were still waiting to be transcribed when the recording ended.")
                || r.starts_with("Some of the audio was still waiting")
        }
    }
}

pub fn chunk_loss_reason(chunks_lost: u64) -> String {
    if chunks_lost == 1 {
        "Some of the audio was still waiting to be transcribed when the recording ended.".to_string()
    } else {
        format!(
            "{} pieces of audio were still waiting to be transcribed when the recording ended.",
            chunks_lost
        )
    }
}

pub fn record_engine_failed(detail: &str) {
    record(engine_failed_reason(detail));
}

pub fn record_engine_unavailable(detail: &str) {
    record(engine_unavailable_reason(detail));
}

pub fn record_drain_stalled() {
    record(drain_stalled_reason());
}

pub fn record_chunk_loss(chunks_lost: u64) {
    record(chunk_loss_reason(chunks_lost));
}

/// Stores the parked reason on the just-saved meeting. Best effort: a failure
/// to write it must never fail the save.
pub async fn persist_pending(pool: &SqlitePool, meeting_id: &str) {
    let Some(reason) = take() else { return };
    if let Err(e) = store_reason(pool, meeting_id, Some(&reason)).await {
        log::warn!("Could not store the transcription failure for {}: {}", meeting_id, e);
    }
}

pub async fn store_reason(
    pool: &SqlitePool,
    meeting_id: &str,
    reason: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE meetings SET transcription_error = ? WHERE id = ?")
        .bind(reason)
        .bind(meeting_id)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    // The slot is process-wide, so tests that touch it are serialised.
    static SLOT_TESTS: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

    #[test]
    fn keeps_the_first_reason_and_take_empties_the_slot() {
        let _serial = SLOT_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        record("first".into());
        record("second".into());
        assert_eq!(take().as_deref(), Some("first"));
        assert_eq!(take(), None);
    }

    #[test]
    fn reset_clears_a_parked_reason() {
        let _serial = SLOT_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        record("stale".into());
        reset();
        assert_eq!(take(), None);
    }

    #[test]
    fn long_engine_errors_are_shortened() {
        let reason = engine_failed_reason(&"x".repeat(1000));
        assert!(reason.chars().count() < 260);
        assert!(reason.ends_with('…'));
        assert_eq!(
            engine_failed_reason("out of memory"),
            "The transcriber stopped with an error: out of memory"
        );
    }

    #[test]
    fn chunk_loss_wording_follows_the_count() {
        assert!(chunk_loss_reason(1).starts_with("Some of the audio"));
        assert!(chunk_loss_reason(3).starts_with("3 pieces of audio"));
    }

    #[tokio::test]
    async fn persist_pending_stores_the_reason_on_the_meeting() {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'T', '2026-09-30T10:00:00Z', '2026-09-30T10:00:00Z')")
            .execute(&pool)
            .await
            .unwrap();
        let _serial = SLOT_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        record_drain_stalled();
        persist_pending(&pool, "m1").await;
        let stored: (Option<String>,) =
            sqlx::query_as("SELECT transcription_error FROM meetings WHERE id = 'm1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(stored.0, Some(drain_stalled_reason()));
        // The slot is consumed: a second save gets nothing.
        assert_eq!(take(), None);
    }
}
