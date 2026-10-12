//! "Transcribe the rest" and "transcribe again", on top of [`WhisperService`]. Moved from the Tauri
//! app's `record_flow/transcribe_rest.rs` and `audio/retranscription.rs`.
//!
//! * The rest listens only to the audio after the end of the stored transcript (minus a 2 s overlap)
//!   and appends new lines. Existing lines keep their ids and corrections.
//! * Again replaces every line of the session with a fresh transcript of the whole recording.
//!
//! Both emit `retranscription-progress`, `retranscription-complete` (with `mode` "rest" or "full")
//! and `retranscription-error`, each carrying the meeting id in both spellings, exactly as the
//! Tauri app does, and share one single-flight guard.

use super::audio;
use super::carry_over;
use super::service::{TranscribedSegment, WhisperService};
use crate::engines::routing::{BatchRouting, Engine, Segment, SegmentEngine};
use crate::host::Host;
use crate::outcome::{RestTranscriber, RETRANSCRIPTION_ERROR};
use crate::partial::{self, dedupe_appended, Line};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use uuid::Uuid;

pub const RETRANSCRIPTION_PROGRESS: &str = "retranscription-progress";
pub const RETRANSCRIPTION_COMPLETE: &str = "retranscription-complete";

/// Existing lines this close to the covered edge are compared for repeats.
const TAIL_LOOKBACK_SECONDS: f64 = 10.0;
const CANCELLED: &str = "Transcription cancelled";

static JOB_RUNNING: AtomicBool = AtomicBool::new(false);

struct JobGuard;

impl JobGuard {
    fn acquire() -> Result<Self, String> {
        JOB_RUNNING
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| JobGuard)
            .map_err(|_| "Another transcription is already running".to_string())
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        JOB_RUNNING.store(false, Ordering::SeqCst);
    }
}

pub fn is_job_running() -> bool {
    JOB_RUNNING.load(Ordering::SeqCst)
}

fn progress(host: &dyn Host, meeting_id: &str, stage: &str, pct: u32, message: &str) {
    host.emit(
        RETRANSCRIPTION_PROGRESS,
        json!({
            "meeting_id": meeting_id, "meetingId": meeting_id, "stage": stage,
            "progress_percentage": pct, "progressPercentage": pct, "message": message,
        }),
    );
}

fn complete(host: &dyn Host, meeting_id: &str, lines: usize, duration: f64, mode: &str) {
    host.emit(
        RETRANSCRIPTION_COMPLETE,
        json!({
            "meeting_id": meeting_id, "meetingId": meeting_id, "segments_count": lines,
            "duration_seconds": duration, "language": Value::Null, "mode": mode,
        }),
    );
}

fn failed(host: &dyn Host, meeting_id: &str, error: &str) {
    host.emit(RETRANSCRIPTION_ERROR, json!({ "meeting_id": meeting_id, "meetingId": meeting_id, "error": error }));
}

// ---------------------------------------------------------------------------
// Stored lines
// ---------------------------------------------------------------------------

struct Row {
    id: String,
    text: String,
    timestamp: String,
    start: f64,
    end: f64,
    confidence: Option<f32>,
    uncertain_word: Option<String>,
    uncertain_start: Option<u32>,
    uncertain_end: Option<u32>,
}

fn rows_from(lines: &[TranscribedSegment]) -> Vec<Row> {
    let now = chrono::Utc::now().to_rfc3339();
    lines
        .iter()
        .map(|l| Row {
            id: format!("transcript-{}", Uuid::new_v4()),
            text: l.text.trim().to_string(),
            timestamp: now.clone(),
            start: l.start_ms / 1000.0,
            end: l.end_ms / 1000.0,
            confidence: l.confidence,
            uncertain_word: l.uncertain_word.clone(),
            uncertain_start: l.uncertain_start,
            uncertain_end: l.uncertain_end,
        })
        .collect()
}

async fn insert_rows(tx: &mut sqlx::SqliteConnection, meeting_id: &str, rows: &[Row]) -> Result<(), String> {
    for r in rows {
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration,
                                      confidence, uncertain_word, uncertain_start, uncertain_end)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&r.id)
        .bind(meeting_id)
        .bind(&r.text)
        .bind(&r.timestamp)
        .bind(r.start)
        .bind(r.end)
        .bind(r.end - r.start)
        .bind(r.confidence)
        .bind(&r.uncertain_word)
        .bind(r.uncertain_start)
        .bind(r.uncertain_end)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("Failed to insert transcript: {e}"))?;
    }
    Ok(())
}

/// Appends `lines` (absolute ms in the recording) after de-duplicating the overlap and records that
/// the audio up to `audio_duration` has been listened to. One transaction; existing rows are only
/// read. Returns how many lines were added.
pub async fn append_lines(
    pool: &SqlitePool,
    meeting_id: &str,
    covered_until_seconds: f64,
    audio_duration: f64,
    lines: Vec<TranscribedSegment>,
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

    // Confidence follows its line to the (possibly moved) start.
    let mut by_start: HashMap<i64, &TranscribedSegment> = HashMap::new();
    for l in &lines {
        by_start.insert(l.start_ms.round() as i64, l);
    }
    let fresh = dedupe_appended(
        &tail,
        lines.iter().map(|l| (l.text.clone(), l.start_ms, l.end_ms)).collect(),
        covered_until_seconds * 1000.0,
    );
    let kept: Vec<TranscribedSegment> = fresh
        .into_iter()
        .map(|(text, start_ms, end_ms)| {
            let known = by_start.get(&(start_ms.round() as i64)).copied();
            TranscribedSegment {
                text,
                start_ms,
                end_ms,
                confidence: known.and_then(|k| k.confidence),
                uncertain_word: known.and_then(|k| k.uncertain_word.clone()),
                uncertain_start: known.and_then(|k| k.uncertain_start),
                uncertain_end: known.and_then(|k| k.uncertain_end),
            }
        })
        .collect();
    let rows = rows_from(&kept);

    let mut tx = pool.begin().await.map_err(|e| format!("Failed to start transaction: {e}"))?;
    insert_rows(&mut tx, meeting_id, &rows).await?;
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
    Ok(rows.len())
}

/// Replaces every line of the session with `lines` in one transaction (so a failure keeps the old
/// transcript) and marks the whole recording as covered.
///
/// The new lines get new ids, so the person's corrections, speaker assignments and quote links are
/// carried over by [`carry_over`]: a correction follows its line only when the new line covers the
/// same time and the engine wrote the same words; otherwise it is parked in
/// `transcript_edits_detached` (readable with [`carry_over::detached_edits`]), never deleted.
pub async fn replace_lines(
    pool: &SqlitePool,
    meeting_id: &str,
    audio_duration: f64,
    lines: &[TranscribedSegment],
) -> Result<usize, String> {
    let rows = rows_from(lines);
    let mut tx = pool.begin().await.map_err(|e| format!("Failed to start transaction: {e}"))?;
    // New line ids would orphan corrections, speaker assignments and quote links: read them first
    // and move what still fits onto the new lines; the rest is parked, never dropped. The rule is
    // in `carry_over`.
    let snapshot = carry_over::snapshot(&mut tx, meeting_id)
        .await
        .map_err(|e| format!("Failed to read the corrections: {e}"))?;
    sqlx::query("DELETE FROM transcripts WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("Failed to delete existing transcripts: {e}"))?;
    insert_rows(&mut tx, meeting_id, &rows).await?;
    let new_lines: Vec<carry_over::NewLine> = rows
        .iter()
        .map(|r| carry_over::NewLine { id: r.id.clone(), text: r.text.clone(), start: r.start, end: r.end })
        .collect();
    carry_over::restore(&mut tx, meeting_id, &snapshot, &new_lines)
        .await
        .map_err(|e| format!("Failed to keep the corrections: {e}"))?;
    sqlx::query("UPDATE meetings SET transcription_error = NULL, transcription_covered_until = ? WHERE id = ?")
        .bind(audio_duration)
        .bind(meeting_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("Failed to record the coverage: {e}"))?;
    tx.commit().await.map_err(|e| format!("Failed to commit transaction: {e}"))?;
    Ok(rows.len())
}

/// Rewrites `transcripts.json` in the session folder from the stored lines, and touches
/// `metadata.json` the way the Tauri app does after a new transcript.
async fn rewrite_files(pool: &SqlitePool, meeting_id: &str, folder: &Path, duration: f64, full: bool) {
    let rows: Result<Vec<(String, String, String, Option<f64>, Option<f64>, Option<f64>)>, _> = sqlx::query_as(
        "SELECT id, transcript, timestamp, audio_start_time, audio_end_time, duration
         FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time, timestamp",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await;
    let Ok(rows) = rows else {
        log::warn!("whisper rest: could not read the transcript for transcripts.json");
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
    let write = |name: &str, tmp: &str, value: &Value| -> std::io::Result<()> {
        let temp = folder.join(tmp);
        std::fs::write(&temp, serde_json::to_string_pretty(value).unwrap_or_default())?;
        std::fs::rename(&temp, folder.join(name))
    };
    if let Err(e) = write("transcripts.json", ".transcripts.json.tmp", &doc) {
        log::warn!("whisper rest: could not write transcripts.json: {e}");
    }
    if full {
        let path = folder.join("metadata.json");
        if let Ok(existing) = std::fs::read_to_string(&path) {
            if let Ok(mut value) = serde_json::from_str::<Value>(&existing) {
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("duration_seconds".into(), json!(duration));
                    obj.insert("retranscribed_at".into(), json!(chrono::Utc::now().to_rfc3339()));
                    obj.insert("status".into(), json!("completed"));
                    obj.insert("transcript_file".into(), json!("transcripts.json"));
                    obj.remove("detected_summary_language");
                }
                let _ = write("metadata.json", ".metadata.json.tmp", &value);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The two jobs
// ---------------------------------------------------------------------------

/// `(stage, percent, message)`; how the blocking worker reports to the async side.
type Emit<'a> = &'a dyn Fn(&str, u32, &str);

fn load_16k(emit: Emit<'_>, audio_path: &Path) -> Result<(Vec<f32>, f64), String> {
    emit("decoding", 5, "Decoding audio file...");
    let decoded = audio::decode_file(audio_path, None).map_err(|e| e.to_string())?;
    let duration = decoded.duration_seconds;
    emit("decoding", 15, "Converting audio format...");
    let samples = decoded.to_whisper_format(None).map_err(|e| e.to_string())?;
    Ok((samples, duration))
}

/// The engine a batch job reads with, and what to tell Whisper when it is Whisper. hviske only when the router picks it
/// for this meeting's language (the one asked for, else the one stored on the meeting, else Settings'); otherwise
/// Whisper, handed exactly the language that was asked for, as before routing.
struct Pick {
    engine: Engine,
    hviske: Option<Arc<dyn SegmentEngine>>,
}

async fn pick_engine(routing: Option<&BatchRouting>, pool: &SqlitePool, meeting_id: &str, language: Option<&str>) -> Pick {
    let Some(routing) = routing else { return Pick { engine: Engine::Whisper, hviske: None } };
    let stored: Option<String> = sqlx::query_scalar("SELECT transcription_language FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .flatten();
    let route = routing.decide_for(language, stored.as_deref());
    match (route.engine, &routing.hviske) {
        (Engine::Hviske, Some(h)) => Pick { engine: Engine::Hviske, hviske: Some(h.clone()) },
        _ => Pick { engine: Engine::Whisper, hviske: None },
    }
}

/// Records which engine read a batch job: replaced by "transcribe again", added to by "transcribe the rest".
async fn record_batch(pool: &SqlitePool, meeting_id: &str, engine: Engine, language: Option<&str>, replace: bool) {
    let language = crate::engines::routing::normalize_language(language);
    let language = if engine == Engine::Hviske { Some("da".to_string()) } else { language };
    let (engines, language) = if replace {
        (vec![engine.provider().to_string()], language)
    } else {
        let row: Option<(Option<String>, Option<String>)> =
            sqlx::query_as("SELECT transcription_engines, transcription_language FROM meetings WHERE id = ?").bind(meeting_id).fetch_optional(pool).await.ok().flatten();
        let (old_engines, old_language) = row.unwrap_or((None, None));
        let mut engines: Vec<String> = old_engines.unwrap_or_default().split(',').filter(|e| !e.is_empty()).map(str::to_string).collect();
        if !engines.iter().any(|e| e == engine.provider()) {
            engines.push(engine.provider().to_string());
        }
        (engines, old_language.or(language))
    };
    crate::recording::save::store_speech_record(pool, meeting_id, &crate::recording::save::SpeechRecord { engines, language }).await;
}

fn transcribe_samples(
    service: &WhisperService,
    hviske: Option<&Arc<dyn SegmentEngine>>,
    emit: Emit<'_>,
    samples: &[f32],
    language: Option<&str>,
    offset_ms: f64,
) -> Result<Vec<TranscribedSegment>, String> {
    emit("vad", 20, "Detecting speech segments...");
    let segments = audio::speech_segments(samples, |pct, found| {
        emit("vad", 20 + pct * 5 / 100, &format!("Detecting speech segments... {pct}% ({found} found)"));
        !service.is_cancelled()
    })
    .map_err(|e| e.to_string())?;
    if segments.is_empty() {
        return Ok(Vec::new());
    }
    emit("transcribing", 25, "Loading transcription engine...");
    let mut lines = if let Some(hviske) = hviske {
        // The Danish engine: a phone cannot hold it next to Whisper, so Whisper is not loaded at all for this job.
        let cut: Vec<Segment> =
            segments.iter().map(|s| Segment { samples: s.samples.clone(), start_ms: s.start_ms, end_ms: s.end_ms }).collect();
        let read = hviske
            .read_segments(&cut, Some("da"), &mut |i, total, secs| {
                let pct = 25 + (i as f32 / total.max(1) as f32 * 55.0) as u32;
                emit("transcribing", pct, &format!("Transcribing segment {} of {} ({:.1}s)...", i + 1, total, secs));
                !service.is_cancelled()
            })?;
        read.into_iter()
            .map(|l| TranscribedSegment {
                text: l.text,
                start_ms: l.start_ms,
                end_ms: l.end_ms,
                confidence: l.confidence,
                uncertain_word: l.uncertain_word,
                uncertain_start: l.uncertain_start,
                uncertain_end: l.uncertain_end,
            })
            .collect()
    } else {
        service.ensure_loaded(None).map_err(|e| e.to_string())?;
        service
            .transcribe_segments(&segments, language, |i, total, secs| {
                let pct = 25 + (i as f32 / total.max(1) as f32 * 55.0) as u32;
                emit(
                    "transcribing",
                    pct,
                    &format!("Transcribing segment {} of {} ({:.1}s)...", i + 1, total, secs),
                );
                true
            })
            .map_err(|e| e.to_string())?
    };
    for l in &mut lines {
        l.start_ms += offset_ms;
        l.end_ms += offset_ms;
    }
    Ok(lines)
}

/// Runs `work` on a blocking thread and forwards the progress it emits to the host as it happens.
async fn run_blocking<T: Send + 'static>(
    host: &dyn Host,
    meeting_id: &str,
    work: impl FnOnce(Emit<'_>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(String, u32, String)>();
    let handle = tokio::task::spawn_blocking(move || {
        let emit = |stage: &str, pct: u32, msg: &str| {
            let _ = tx.send((stage.to_string(), pct, msg.to_string()));
        };
        work(&emit)
    });
    while let Some((stage, pct, msg)) = rx.recv().await {
        progress(host, meeting_id, &stage, pct, &msg);
    }
    handle.await.map_err(|e| format!("Transcription task failed: {e}"))?
}

/// Transcribes only what the stored transcript is missing and appends it. Returns when done.
pub async fn run_transcribe_rest(
    service: &Arc<WhisperService>,
    pool: &SqlitePool,
    host: &dyn Host,
    meeting_id: &str,
    language: Option<String>,
) -> Result<(), String> {
    run_transcribe_rest_routed(service, None, pool, host, meeting_id, language).await
}

/// The same, with the engine picked by the meeting's language when `routing` is given (hviske for Danish).
pub async fn run_transcribe_rest_routed(
    service: &Arc<WhisperService>,
    routing: Option<&BatchRouting>,
    pool: &SqlitePool,
    host: &dyn Host,
    meeting_id: &str,
    language: Option<String>,
) -> Result<(), String> {
    let pick = pick_engine(routing, pool, meeting_id, language.as_deref()).await;
    let result = async {
        let coverage = partial::load_coverage(pool, meeting_id).await?;
        let folder = coverage.folder.clone().ok_or("This session has no saved audio.")?;
        let audio_duration = coverage.audio_duration.ok_or("This session has no saved audio.")?;
        if !coverage.partial {
            return Err("The whole recording is already transcribed.".to_string());
        }
        let _guard = JobGuard::acquire()?;
        service.reset_cancel();
        let audio_path = crate::audio_files::find_audio_file(&folder).map_err(|e| e.to_string())?;
        let resume_seconds = partial::resume_from_seconds(coverage.transcribed_until);
        let covered_until = coverage.transcribed_until.unwrap_or(0.0);

        let svc = service.clone();
        let language_for_work = language.clone();
        let hviske = pick.hviske.clone();
        let lines = run_blocking(host, meeting_id, move |emit| {
            let (samples, _) = load_16k(emit, &audio_path)?;
            let skip = ((resume_seconds * audio::SAMPLE_RATE as f64) as usize).min(samples.len());
            let slice = &samples[skip..];
            if slice.len() < 1_600 {
                return Ok(Vec::new());
            }
            transcribe_samples(&svc, hviske.as_ref(), emit, slice, language_for_work.as_deref(), resume_seconds * 1000.0)
        })
        .await?;

        if service.is_cancelled() {
            return Err(CANCELLED.to_string());
        }
        progress(host, meeting_id, "saving", 80, "Saving transcripts...");
        let added = append_lines(pool, meeting_id, covered_until, audio_duration, lines).await?;
        if added > 0 {
            record_batch(pool, meeting_id, pick.engine, language.as_deref(), false).await;
        }
        log::info!("whisper rest: appended {added} line(s) to {meeting_id}");
        progress(host, meeting_id, "saving", 90, "Writing transcript files...");
        rewrite_files(pool, meeting_id, &folder, audio_duration, false).await;
        crate::meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
        progress(host, meeting_id, "complete", 100, "Transcription complete");
        complete(host, meeting_id, added, audio_duration, "rest");
        Ok(())
    }
    .await;
    service.release_after_batch();
    if let Some(h) = &pick.hviske {
        h.unload();
    }
    if let Err(e) = &result {
        failed(host, meeting_id, e);
    }
    result
}

/// Transcribes the whole recording again and replaces the transcript. Returns when done.
pub async fn run_retranscribe(
    service: &Arc<WhisperService>,
    pool: &SqlitePool,
    host: &dyn Host,
    meeting_id: &str,
    language: Option<String>,
) -> Result<(), String> {
    run_retranscribe_routed(service, None, pool, host, meeting_id, language).await
}

/// The same, with the engine picked by the meeting's language when `routing` is given (hviske for Danish).
pub async fn run_retranscribe_routed(
    service: &Arc<WhisperService>,
    routing: Option<&BatchRouting>,
    pool: &SqlitePool,
    host: &dyn Host,
    meeting_id: &str,
    language: Option<String>,
) -> Result<(), String> {
    let pick = pick_engine(routing, pool, meeting_id, language.as_deref()).await;
    let result = async {
        let coverage = partial::load_coverage(pool, meeting_id).await?;
        let folder = coverage.folder.clone().ok_or("This session has no saved audio.")?;
        let audio_path = crate::audio_files::find_audio_file(&folder).map_err(|e| e.to_string())?;
        let _guard = JobGuard::acquire()?;
        service.reset_cancel();

        let svc = service.clone();
        let language_for_work = language.clone();
        let hviske = pick.hviske.clone();
        let (lines, duration) = run_blocking(host, meeting_id, move |emit| {
            let (samples, duration) = load_16k(emit, &audio_path)?;
            let lines = transcribe_samples(&svc, hviske.as_ref(), emit, &samples, language_for_work.as_deref(), 0.0)?;
            Ok((lines, duration))
        })
        .await?;

        if service.is_cancelled() {
            return Err(CANCELLED.to_string());
        }
        if lines.is_empty() {
            // Keep the old transcript: replacing it with nothing would lose work.
            return Err("No speech detected in audio file".to_string());
        }
        progress(host, meeting_id, "saving", 80, "Saving transcripts...");
        let count = replace_lines(pool, meeting_id, duration, &lines).await?;
        record_batch(pool, meeting_id, pick.engine, language.as_deref(), true).await;
        progress(host, meeting_id, "saving", 90, "Writing transcript files...");
        rewrite_files(pool, meeting_id, &folder, duration, true).await;
        crate::meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
        progress(host, meeting_id, "complete", 100, "Retranscription complete");
        complete(host, meeting_id, count, duration, "full");
        Ok(())
    }
    .await;
    service.release_after_batch();
    if let Some(h) = &pick.hviske {
        h.unload();
    }
    if let Err(e) = &result {
        failed(host, meeting_id, e);
    }
    result
}

/// The host's "transcribe the rest" seam, over Whisper.
pub struct WhisperRest(pub Arc<WhisperService>, pub Option<BatchRouting>);

impl RestTranscriber for WhisperRest {
    fn transcribe_rest<'a>(
        &'a self,
        pool: &'a SqlitePool,
        host: &'a dyn Host,
        meeting_id: &'a str,
    ) -> crate::importing::BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { run_transcribe_rest_routed(&self.0, self.1.as_ref(), pool, host, meeting_id, None).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    async fn seed(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES ('m1', 'T', datetime('now'), datetime('now'), '/tmp/x')")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration) VALUES ('t1', 'm1', 'hello there', 'x', 0.0, 10.0, 10.0)")
            .execute(pool)
            .await
            .unwrap();
    }

    fn seg(text: &str, start: f64, end: f64, conf: Option<f32>) -> TranscribedSegment {
        TranscribedSegment {
            text: text.into(),
            start_ms: start,
            end_ms: end,
            confidence: conf,
            uncertain_word: None,
            uncertain_start: None,
            uncertain_end: None,
        }
    }

    #[tokio::test]
    async fn append_adds_new_lines_keeps_old_ones_and_their_confidence() {
        let pool = test_pool().await;
        seed(&pool).await;
        let n = append_lines(
            &pool,
            "m1",
            10.0,
            30.0,
            vec![seg("hello there", 8_000.0, 10_100.0, None), seg("brand new line", 12_000.0, 15_000.0, Some(0.8))],
        )
        .await
        .unwrap();
        assert_eq!(n, 1, "the repeat of the tail is dropped");
        let rows: Vec<(String, Option<f32>)> =
            sqlx::query_as("SELECT transcript, confidence FROM transcripts WHERE meeting_id = 'm1' ORDER BY audio_start_time")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(rows[0].0, "hello there");
        assert_eq!(rows[1], ("brand new line".to_string(), Some(0.8)));
        let covered: Option<f64> = sqlx::query_scalar("SELECT transcription_covered_until FROM meetings WHERE id = 'm1'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(covered, Some(30.0));
    }

    #[tokio::test]
    async fn replace_swaps_the_whole_transcript() {
        let pool = test_pool().await;
        seed(&pool).await;
        let n = replace_lines(&pool, "m1", 20.0, &[seg("fresh", 0.0, 2_000.0, Some(0.9))]).await.unwrap();
        assert_eq!(n, 1);
        let texts: Vec<String> = sqlx::query_scalar("SELECT transcript FROM transcripts WHERE meeting_id = 'm1'")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(texts, vec!["fresh".to_string()]);
    }

    #[test]
    fn only_one_job_runs_at_a_time() {
        let first = JobGuard::acquire().unwrap();
        assert!(JobGuard::acquire().is_err());
        drop(first);
        assert!(JobGuard::acquire().is_ok());
    }
}
