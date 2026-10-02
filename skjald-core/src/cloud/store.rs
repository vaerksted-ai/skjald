//! Storing the lines a cloud job returns, the way the on-device transcriber would have stored them.
//!
//! Idempotent: lines the stored transcript already covers are dropped (`partial::dedupe_appended`),
//! so a repeat never duplicates a row and never touches a line, or a correction, that exists.
//! (The on-device equivalents are `whisper::rest::append_lines`, which needs the `whisper` feature
//! for its segment type, and the Tauri crate's `transcribe_rest`.)

use std::path::Path;

use serde_json::{json, Value};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::partial::{dedupe_appended, Line};

/// Existing lines this close to the covered edge are compared for repeats.
const TAIL_LOOKBACK_SECONDS: f64 = 10.0;

/// Appends `new_lines` (`(text, start_ms, end_ms)`, absolute in the recording) after de-duplicating
/// the overlap with what is stored, and records that the audio up to `audio_duration` has been
/// covered. One transaction. Returns how many lines were added.
pub async fn append_lines(
    pool: &SqlitePool,
    meeting_id: &str,
    covered_until_seconds: f64,
    audio_duration: f64,
    new_lines: Vec<Line>,
) -> Result<usize, String> {
    let tail_rows: Vec<(String, f64, f64)> = sqlx::query_as(
        "SELECT transcript, audio_start_time, audio_end_time FROM transcripts
         WHERE meeting_id = ? AND audio_end_time IS NOT NULL AND audio_end_time > ?",
    )
    .bind(meeting_id)
    .bind(covered_until_seconds - TAIL_LOOKBACK_SECONDS)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("Failed to read the transcript: {e}"))?;
    let tail: Vec<Line> = tail_rows.into_iter().map(|(t, s, e)| (t, s * 1000.0, e * 1000.0)).collect();
    let fresh = dedupe_appended(&tail, new_lines, covered_until_seconds * 1000.0);

    let now = chrono::Utc::now().to_rfc3339();
    let mut tx = pool.begin().await.map_err(|e| format!("Failed to start transaction: {e}"))?;
    for (text, start_ms, end_ms) in &fresh {
        let (start, end) = (start_ms / 1000.0, end_ms / 1000.0);
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(format!("transcript-{}", Uuid::new_v4()))
        .bind(meeting_id)
        .bind(text.trim())
        .bind(&now)
        .bind(start)
        .bind(end)
        .bind(end - start)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("Failed to insert transcript: {e}"))?;
    }
    sqlx::query(
        "UPDATE meetings SET transcription_error = NULL,
                transcription_covered_until = MAX(COALESCE(transcription_covered_until, 0), ?)
         WHERE id = ?",
    )
    .bind(audio_duration)
    .bind(meeting_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("Failed to record the coverage: {e}"))?;
    tx.commit().await.map_err(|e| format!("Failed to commit transaction: {e}"))?;
    Ok(fresh.len())
}

/// Rewrites `transcripts.json` in the session folder from the stored lines.
pub async fn rewrite_transcripts_json(pool: &SqlitePool, meeting_id: &str, folder: &Path) {
    let rows: Result<Vec<(String, String, String, Option<f64>, Option<f64>, Option<f64>)>, _> = sqlx::query_as(
        "SELECT id, transcript, timestamp, audio_start_time, audio_end_time, duration
         FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time, timestamp",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await;
    let Ok(rows) = rows else {
        log::warn!("cloud: could not read the transcript for transcripts.json");
        return;
    };
    let segments: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(i, (id, text, ts, start, end, dur))| {
            json!({ "id": id, "text": text, "timestamp": ts, "audio_start_time": start,
                    "audio_end_time": end, "duration": dur, "sequence_id": i })
        })
        .collect();
    let doc = json!({
        "version": "1.0", "last_updated": chrono::Utc::now().to_rfc3339(),
        "total_segments": segments.len(), "segments": segments,
    });
    let temp = folder.join(".transcripts.json.tmp");
    let write = std::fs::write(&temp, serde_json::to_string_pretty(&doc).unwrap_or_default())
        .and_then(|_| std::fs::rename(&temp, folder.join("transcripts.json")));
    if let Err(e) = write {
        log::warn!("cloud: could not write transcripts.json: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn a_repeat_never_duplicates_a_line() {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('c1', 'M', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(&pool)
            .await
            .unwrap();
        let lines: Vec<Line> = vec![("hej med dig".into(), 0.0, 2000.0), ("goddag".into(), 2500.0, 4000.0)];
        assert_eq!(append_lines(&pool, "c1", 0.0, 60.0, lines.clone()).await.unwrap(), 2);
        assert_eq!(append_lines(&pool, "c1", 60.0, 60.0, lines).await.unwrap(), 0, "the same lines again add nothing");
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'c1'").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 2);
    }
}
