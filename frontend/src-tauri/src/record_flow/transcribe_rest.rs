//! "Transcribe the rest": transcribe only the audio after the end of a partial
//! transcript and append the new lines.
//!
//! Existing lines are never touched: their ids stay, and `transcript_edits`
//! (user corrections keyed by line id) is not read or written. Progress and
//! completion use the retranscription events, with `meetingId` in every payload.

use super::events;
use super::partial::{self, dedupe_appended, Line};
use crate::audio::common::{create_scored_transcript_segments, unload_engine_after_batch, write_transcripts_json, BatchEngine};
use crate::audio::transcription::confidence::{score_key, ScoreMap};
use crate::audio::decoder::decode_audio_file;
use crate::audio::retranscription::{
    emit_progress, find_audio_file, is_retranscription_cancelled, reset_retranscription_cancel,
    transcribe_vad_segments, RetranscriptionGuard, VAD_REDEMPTION_TIME_MS,
};
use crate::audio::vad::get_speech_chunks_with_progress;
use crate::state::AppState;
use anyhow::{anyhow, Result};
use log::{error, info, warn};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

const CANCELLED: &str = "Transcription cancelled";
/// Existing lines this close to the covered edge are compared for repeats.
const TAIL_LOOKBACK_SECONDS: f64 = 10.0;

/// Which local engine the configured transcription provider means.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LocalEngine {
    Whisper,
    Parakeet,
    Hviske,
}

impl From<LocalEngine> for BatchEngine {
    fn from(engine: LocalEngine) -> Self {
        match engine {
            LocalEngine::Whisper => BatchEngine::Whisper,
            LocalEngine::Parakeet => BatchEngine::Parakeet,
            LocalEngine::Hviske => BatchEngine::Hviske,
        }
    }
}

/// `None` provider (no settings saved yet) means the default, Whisper. Cloud
/// providers cannot transcribe a stored file, so they are refused.
pub fn engine_for_provider(provider: Option<&str>) -> Result<LocalEngine, String> {
    match provider {
        None | Some("localWhisper") | Some("whisper") => Ok(LocalEngine::Whisper),
        Some("parakeet") => Ok(LocalEngine::Parakeet),
        Some("hviske") => Ok(LocalEngine::Hviske),
        Some(_) => Err(
            "Transcribing the rest needs a transcription model on this device. Choose Whisper, Parakeet or the Danish model in Settings."
                .to_string(),
        ),
    }
}

/// How many lines were appended, and how far the transcript now reaches.
#[derive(Debug, Clone, PartialEq)]
pub struct Appended {
    pub lines: usize,
}

/// Appends `new_lines` (absolute ms in the recording) to the meeting's
/// transcript after de-duplicating the overlap, and records that the audio up
/// to `audio_duration` has been listened to. One transaction; existing rows are
/// only read. Clears the stored failure reason.
pub async fn append_lines(
    pool: &SqlitePool,
    meeting_id: &str,
    covered_until_seconds: f64,
    audio_duration: f64,
    new_lines: Vec<Line>,
) -> Result<Appended> {
    append_scored_lines(
        pool,
        meeting_id,
        covered_until_seconds,
        audio_duration,
        new_lines,
        &ScoreMap::new(),
    )
    .await
}

/// [`append_lines`] that also stores each new line's confidence (`scores` is keyed by
/// the line's start in ms, after the resume offset; see `confidence::score_key`).
pub async fn append_scored_lines(
    pool: &SqlitePool,
    meeting_id: &str,
    covered_until_seconds: f64,
    audio_duration: f64,
    new_lines: Vec<Line>,
    scores: &ScoreMap,
) -> Result<Appended> {
    let covered_ms = covered_until_seconds * 1000.0;
    let tail_rows: Vec<(String, f64, f64)> = sqlx::query_as(
        "SELECT transcript, audio_start_time, audio_end_time FROM transcripts
         WHERE meeting_id = ? AND audio_end_time IS NOT NULL AND audio_end_time > ?",
    )
    .bind(meeting_id)
    .bind(covered_until_seconds - TAIL_LOOKBACK_SECONDS)
    .fetch_all(pool)
    .await
    .map_err(|e| anyhow!("Failed to read the transcript: {}", e))?;
    let tail: Vec<Line> = tail_rows
        .into_iter()
        .map(|(text, start, end)| (text, start * 1000.0, end * 1000.0))
        .collect();

    let fresh = dedupe_appended(&tail, new_lines, covered_ms);
    let segments = create_scored_transcript_segments(&fresh, scores);

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| anyhow!("Failed to start transaction: {}", e))?;
    for segment in &segments {
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration,
                                      confidence, uncertain_word, uncertain_start, uncertain_end)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&segment.id)
        .bind(meeting_id)
        .bind(&segment.text)
        .bind(&segment.timestamp)
        .bind(segment.audio_start_time)
        .bind(segment.audio_end_time)
        .bind(segment.duration)
        .bind(segment.confidence)
        .bind(&segment.uncertain_word)
        .bind(segment.uncertain_start)
        .bind(segment.uncertain_end)
        .execute(&mut *tx)
        .await
        .map_err(|e| anyhow!("Failed to insert transcript: {}", e))?;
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
    .map_err(|e| anyhow!("Failed to record the coverage: {}", e))?;
    tx.commit()
        .await
        .map_err(|e| anyhow!("Failed to commit transaction: {}", e))?;
    Ok(Appended { lines: segments.len() })
}

/// Rewrites transcripts.json in the meeting folder from the stored lines.
pub(crate) async fn rewrite_transcripts_json(pool: &SqlitePool, meeting_id: &str, folder: &Path) {
    let rows: Result<Vec<(String, String, String, Option<f64>, Option<f64>, Option<f64>)>, _> = sqlx::query_as(
        "SELECT id, transcript, timestamp, audio_start_time, audio_end_time, duration
         FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time, timestamp",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await;
    match rows {
        Ok(rows) => {
            let segments: Vec<crate::api::TranscriptSegment> = rows
                .into_iter()
                .map(|(id, text, timestamp, start, end, duration)| crate::api::TranscriptSegment {
                    id,
                    text,
                    timestamp,
                    audio_start_time: start,
                    audio_end_time: end,
                    duration,
                    confidence: None,
                    uncertain_word: None,
                    uncertain_start: None,
                    uncertain_end: None,
                })
                .collect();
            if let Err(e) = write_transcripts_json(folder, &segments) {
                warn!("Failed to write transcripts.json: {}", e);
            }
        }
        Err(e) => warn!("Failed to read the transcript for transcripts.json: {}", e),
    }
}

async fn configured_provider(pool: &SqlitePool) -> Result<Option<String>, String> {
    let row: Option<(String,)> = sqlx::query_as("SELECT provider FROM transcript_settings WHERE id = '1'")
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("Failed to read the transcription settings: {}", e))?;
    Ok(row.map(|r| r.0))
}

struct Run {
    meeting_id: String,
    folder: PathBuf,
    transcribed_until: Option<f64>,
    audio_duration: f64,
    language: Option<String>,
    engine: LocalEngine,
}

/// Returns how many lines were appended.
async fn run<R: Runtime>(app: &AppHandle<R>, job: Run) -> Result<usize> {
    let meeting_id = job.meeting_id.as_str();
    let audio_path = find_audio_file(&job.folder)?;
    let resume_seconds = partial::resume_from_seconds(job.transcribed_until);
    let covered_until = job.transcribed_until.unwrap_or(0.0);

    emit_progress(app, meeting_id, "decoding", 5, "Decoding audio file...");
    let decoded = tokio::task::spawn_blocking(move || decode_audio_file(&audio_path))
        .await
        .map_err(|e| anyhow!("Decode task panicked: {}", e))??;
    if is_retranscription_cancelled() {
        return Err(anyhow!(CANCELLED));
    }

    emit_progress(app, meeting_id, "decoding", 15, "Converting audio format...");
    let samples = tokio::task::spawn_blocking(move || decoded.to_whisper_format())
        .await
        .map_err(|e| anyhow!("Resample task panicked: {}", e))?;
    let skip = ((resume_seconds * 16_000.0) as usize).min(samples.len());
    let slice = samples[skip..].to_vec();
    drop(samples);
    info!(
        "Transcribing the rest of {} from {:.1}s ({} samples)",
        meeting_id,
        resume_seconds,
        slice.len()
    );

    let mut new_lines: Vec<Line> = Vec::new();
    let mut scores = ScoreMap::new();
    if slice.len() >= 1600 {
        emit_progress(app, meeting_id, "vad", 20, "Detecting speech segments...");
        let app_for_vad = app.clone();
        let id_for_vad = meeting_id.to_string();
        let segments = tokio::task::spawn_blocking(move || {
            get_speech_chunks_with_progress(&slice, VAD_REDEMPTION_TIME_MS, |vad_progress, found| {
                emit_progress(
                    &app_for_vad,
                    &id_for_vad,
                    "vad",
                    20 + (vad_progress as f32 * 0.05) as u32,
                    &format!("Detecting speech segments... {}% ({} found)", vad_progress, found),
                );
                !is_retranscription_cancelled()
            })
        })
        .await
        .map_err(|e| anyhow!("VAD task panicked: {}", e))?
        .map_err(|e| anyhow!("VAD processing failed: {}", e))?;
        if is_retranscription_cancelled() {
            return Err(anyhow!(CANCELLED));
        }

        if !segments.is_empty() {
            let model = None;
            let transcribed = transcribe_vad_segments(
                app,
                meeting_id,
                &segments,
                job.language.clone(),
                model,
                job.engine.into(),
            )
            .await?;
            let offset_ms = resume_seconds * 1000.0;
            // The scores follow their lines to the shifted start times.
            for (_, start, _) in &transcribed.lines {
                if let Some(known) = transcribed.scores.get(&score_key(*start)) {
                    scores.insert(score_key(start + offset_ms), known.clone());
                }
            }
            new_lines = transcribed
                .lines
                .into_iter()
                .map(|(text, start, end)| (text, start + offset_ms, end + offset_ms))
                .collect();
        } else {
            info!("No speech in the rest of {}", meeting_id);
        }
    }
    if is_retranscription_cancelled() {
        return Err(anyhow!(CANCELLED));
    }

    emit_progress(app, meeting_id, "saving", 80, "Saving transcripts...");
    let state = app
        .try_state::<AppState>()
        .ok_or_else(|| anyhow!("App state not available"))?;
    let pool = state.db_manager.pool();
    let appended = append_scored_lines(pool, meeting_id, covered_until, job.audio_duration, new_lines, &scores).await?;
    info!("Appended {} line(s) to {}", appended.lines, meeting_id);

    emit_progress(app, meeting_id, "saving", 90, "Writing transcript files...");
    rewrite_transcripts_json(pool, meeting_id, &job.folder).await;
    crate::meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
    emit_progress(app, meeting_id, "complete", 100, "Transcription complete");
    Ok(appended.lines)
}

/// Transcribes only the audio after the end of the stored transcript (minus a
/// 2 s overlap) and appends the new lines. Returns as soon as the run has
/// started; progress, completion and failure arrive as `retranscription-progress`,
/// `retranscription-complete` and `retranscription-error` events (payloads carry
/// `meetingId`; the complete event has `mode: "rest"`). Refuses when there is no
/// audio, when the transcript already reaches the end, when a recording is in
/// progress, or when another transcription run is going.
#[tauri::command]
pub async fn api_transcribe_rest<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
    language: Option<String>,
    // The meeting's summary language, for a cloud job (it writes the outcome with the transcript).
    summary_language: Option<String>,
) -> Result<(), String> {
    let _awake = crate::recording_session::KeepAwake::new(&app);
    let pool = state.db_manager.pool();
    let coverage = partial::load_coverage(pool, &meeting_id).await?;
    let folder = coverage
        .folder
        .clone()
        .ok_or_else(|| "This session has no saved audio.".to_string())?;
    let audio_duration = coverage
        .audio_duration
        .ok_or_else(|| "This session has no saved audio.".to_string())?;
    if !coverage.partial {
        return Err("The whole recording is already transcribed.".to_string());
    }
    if crate::audio::recording_commands::is_recording().await {
        return Err("Stop the recording before transcribing the rest.".to_string());
    }
    // Skjald Cloud: the job runs again from the start of the recording (the service has no partial
    // resume); lines the transcript already has are kept and not duplicated.
    if crate::cloud_run::processor_if_cloud(pool).await.is_some() {
        super::cloud_process::start_job(&app, &meeting_id, summary_language, language).await?;
        return Ok(());
    }
    let engine = engine_for_provider(configured_provider(pool).await?.as_deref())?;

    // Single flight, shared with retranscription: one batch job on the engines.
    let guard = RetranscriptionGuard::acquire()?;
    reset_retranscription_cancel();

    let language = language.or_else(crate::get_language_preference_internal);
    let job = Run {
        meeting_id: meeting_id.clone(),
        folder,
        transcribed_until: coverage.transcribed_until,
        audio_duration,
        language: language.clone(),
        engine,
    };
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        let result = run(&app, job).await;
        unload_engine_after_batch(engine.into()).await;
        match result {
            Ok(lines) => {
                let _ = app.emit(
                    events::RETRANSCRIPTION_COMPLETE,
                    events::retranscription_complete_payload(
                        &meeting_id,
                        lines,
                        audio_duration,
                        language.as_deref(),
                        "rest",
                    ),
                );
            }
            Err(e) => {
                error!("Transcribing the rest of {} failed: {}", meeting_id, e);
                let _ = app.emit(
                    events::RETRANSCRIPTION_ERROR,
                    events::retranscription_error_payload(&meeting_id, &e.to_string()),
                );
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[test]
    fn provider_maps_to_a_local_engine() {
        assert_eq!(engine_for_provider(None), Ok(LocalEngine::Whisper));
        assert_eq!(engine_for_provider(Some("localWhisper")), Ok(LocalEngine::Whisper));
        assert_eq!(engine_for_provider(Some("parakeet")), Ok(LocalEngine::Parakeet));
        assert_eq!(engine_for_provider(Some("hviske")), Ok(LocalEngine::Hviske));
        assert!(engine_for_provider(Some("deepgram")).is_err());
    }

    async fn seed(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, transcription_error) VALUES ('m1', 'T', '2026-09-30T10:00:00Z', '2026-09-30T10:00:00Z', 'stopped')")
            .execute(pool)
            .await
            .unwrap();
        for (id, text, start, end) in [
            ("keep-1", "Hello everyone", 0.0, 5.0),
            ("keep-2", "Vi ses på torsdag", 95.0, 100.0),
        ] {
            sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration) VALUES (?, 'm1', ?, '2026-09-30T10:00:00Z', ?, ?, ?)")
                .bind(id)
                .bind(text)
                .bind(start)
                .bind(end)
                .bind(end - start)
                .execute(pool)
                .await
                .unwrap();
        }
        sqlx::query("INSERT INTO transcript_edits (meeting_id, line_id, text, speaker_id, created_at) VALUES ('m1', 'keep-2', 'Vi ses paa torsdag', NULL, '2026-09-30T11:00:00Z')")
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn append_adds_new_lines_and_leaves_existing_lines_and_edits_alone() {
        let pool = test_pool().await;
        seed(&pool).await;
        let new_lines = vec![
            ("Vi ses på torsdag".to_string(), 98_000.0, 100_200.0), // the overlap, repeated
            ("Next topic then".to_string(), 101_000.0, 106_000.0),
            ("And finally".to_string(), 107_000.0, 110_000.0),
        ];
        let appended = append_lines(&pool, "m1", 100.0, 110.0, new_lines).await.unwrap();
        assert_eq!(appended.lines, 2);

        let rows: Vec<(String, String, f64)> =
            sqlx::query_as("SELECT id, transcript, audio_start_time FROM transcripts WHERE meeting_id = 'm1' ORDER BY audio_start_time")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].0, "keep-1");
        assert_eq!(rows[1].0, "keep-2");
        assert_eq!(rows[1].1, "Vi ses på torsdag", "existing text is not rewritten");
        assert_eq!(rows[2].1, "Next topic then");
        assert_eq!(rows[3].1, "And finally");

        let edit: (Option<String>,) =
            sqlx::query_as("SELECT text FROM transcript_edits WHERE meeting_id = 'm1' AND line_id = 'keep-2'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(edit.0.as_deref(), Some("Vi ses paa torsdag"));

        let meeting: (Option<String>, Option<f64>) =
            sqlx::query_as("SELECT transcription_error, transcription_covered_until FROM meetings WHERE id = 'm1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(meeting.0, None, "the failure reason is cleared");
        assert_eq!(meeting.1, Some(110.0));
    }

    #[tokio::test]
    async fn appended_lines_keep_the_confidence_the_engine_gave_them() {
        use crate::audio::transcription::confidence::{LineConfidence, UncertainWord};
        let pool = test_pool().await;
        seed(&pool).await;
        let mut scores = ScoreMap::new();
        scores.insert(
            score_key(101_000.0),
            LineConfidence {
                confidence: 0.42,
                uncertain: Some(UncertainWord { text: "topic".into(), start: 5, end: 10, probability: 0.2 }),
            },
        );
        let new_lines = vec![
            ("Next topic then".to_string(), 101_000.0, 106_000.0),
            ("And finally".to_string(), 107_000.0, 110_000.0), // no score: stays NULL
        ];
        append_scored_lines(&pool, "m1", 100.0, 110.0, new_lines, &scores).await.unwrap();

        let rows: Vec<(String, Option<f64>, Option<String>, Option<i64>, Option<i64>)> = sqlx::query_as(
            "SELECT transcript, confidence, uncertain_word, uncertain_start, uncertain_end FROM transcripts
             WHERE meeting_id = 'm1' AND audio_start_time > 100 ORDER BY audio_start_time",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert!((rows[0].1.unwrap() - 0.42).abs() < 1e-6);
        assert_eq!((rows[0].2.as_deref(), rows[0].3, rows[0].4), (Some("topic"), Some(5), Some(10)));
        assert_eq!(rows[1].1, None);
        assert_eq!(rows[1].2, None);
    }

    #[tokio::test]
    async fn append_with_no_new_speech_still_marks_the_audio_as_covered() {
        let pool = test_pool().await;
        seed(&pool).await;
        let appended = append_lines(&pool, "m1", 100.0, 300.0, vec![]).await.unwrap();
        assert_eq!(appended.lines, 0);
        let c = partial::load_coverage(&pool, "m1").await.unwrap();
        assert_eq!(c.transcribed_until, Some(300.0));
    }

    #[tokio::test]
    async fn second_append_of_the_same_run_is_harmless_to_existing_lines() {
        let pool = test_pool().await;
        seed(&pool).await;
        let lines = vec![("Next topic then".to_string(), 101_000.0, 106_000.0)];
        append_lines(&pool, "m1", 100.0, 110.0, lines.clone()).await.unwrap();
        // A repeat would start from the new edge (106 s); the same line is inside it.
        let again = append_lines(&pool, "m1", 106.0, 110.0, lines).await.unwrap();
        assert_eq!(again.lines, 0);
        let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm1'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count.0, 3);
    }
}
