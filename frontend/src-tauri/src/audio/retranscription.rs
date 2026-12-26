// Retranscription module - allows re-processing stored audio with different settings

use crate::audio::decoder::decode_audio_file;
use crate::audio::vad::get_speech_chunks_with_progress;
use super::common::{create_scored_transcript_segments, split_segment_at_silence, write_transcripts_json, BatchEngine};
use super::transcription::confidence::{score_key, ScoreMap};
use crate::config::{DEFAULT_WHISPER_MODEL, DEFAULT_PARAKEET_MODEL};
use crate::parakeet_engine::ParakeetEngine;
use crate::record_flow::events;
use crate::state::AppState;
use crate::whisper_engine::WhisperEngine;
use anyhow::{anyhow, Result};
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// Global flag to track if retranscription is in progress
static RETRANSCRIPTION_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// Global flag to signal cancellation
static RETRANSCRIPTION_CANCELLED: AtomicBool = AtomicBool::new(false);

/// RAII guard for RETRANSCRIPTION_IN_PROGRESS flag
/// Ensures flag is cleared even if retranscription panics or returns early
pub(crate) struct RetranscriptionGuard;

impl RetranscriptionGuard {
    /// Create guard and set flag atomically
    pub(crate) fn acquire() -> Result<Self, String> {
        if RETRANSCRIPTION_IN_PROGRESS
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("Retranscription already in progress".to_string());
        }
        Ok(RetranscriptionGuard)
    }
}

impl Drop for RetranscriptionGuard {
    fn drop(&mut self) {
        RETRANSCRIPTION_IN_PROGRESS.store(false, Ordering::SeqCst);
    }
}

/// VAD redemption time in milliseconds - bridges natural pauses in speech
/// Batch processing needs longer redemption (2000ms) than the live pipeline
/// (500ms) because the entire file is processed at once by VAD with no
/// latency requirement, and short redemption fragments speech at every
/// natural sentence/topic pause (500ms-2s)
pub(crate) const VAD_REDEMPTION_TIME_MS: u32 = 2000;

/// Progress update emitted during retranscription
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetranscriptionProgress {
    pub meeting_id: String,
    pub stage: String, // "decoding", "transcribing", "saving"
    pub progress_percentage: u32,
    pub message: String,
}

/// Result of retranscription
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetranscriptionResult {
    pub meeting_id: String,
    pub segments_count: usize,
    pub duration_seconds: f64,
    pub language: Option<String>,
}

/// Error during retranscription
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetranscriptionError {
    pub meeting_id: String,
    pub error: String,
}

/// Check if retranscription is currently in progress
pub fn is_retranscription_in_progress() -> bool {
    RETRANSCRIPTION_IN_PROGRESS.load(Ordering::SeqCst)
}

/// Clears a previous cancel request; call once the guard is held.
pub(crate) fn reset_retranscription_cancel() {
    RETRANSCRIPTION_CANCELLED.store(false, Ordering::SeqCst);
}

/// Whether the user asked to cancel the running (re)transcription.
pub(crate) fn is_retranscription_cancelled() -> bool {
    RETRANSCRIPTION_CANCELLED.load(Ordering::SeqCst)
}

/// Cancel ongoing retranscription
pub fn cancel_retranscription() {
    RETRANSCRIPTION_CANCELLED.store(true, Ordering::SeqCst);
}

/// Start retranscription of a meeting's audio
pub async fn start_retranscription<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
    meeting_folder_path: String,
    language: Option<String>,
    model: Option<String>,
    provider: Option<String>,
) -> Result<RetranscriptionResult> {
    // Acquire guard - ensures flag is cleared even on panic/early return
    let _guard = RetranscriptionGuard::acquire().map_err(|e| anyhow!(e))?;
    let _awake = crate::recording_session::KeepAwake::new(&app);

    // Reset cancellation flag
    RETRANSCRIPTION_CANCELLED.store(false, Ordering::SeqCst);

    let batch_engine = BatchEngine::from_provider(provider.as_deref());
    let result = run_retranscription(app.clone(), meeting_id.clone(), meeting_folder_path, language, model, provider).await;

    // Unload the engine after the batch job (success, failure, or cancellation)
    super::common::unload_engine_after_batch(batch_engine).await;

    // Guard will automatically clear flag on drop
    // No need for manual: RETRANSCRIPTION_IN_PROGRESS.store(false, Ordering::SeqCst);

    match &result {
        Ok(res) => {
            // Who spoke is worked out again before the caller goes on to write the outcome.
            identify_speakers(&app, &res.meeting_id).await;
            let _ = app.emit(
                events::RETRANSCRIPTION_COMPLETE,
                events::retranscription_complete_payload(
                    &res.meeting_id,
                    res.segments_count,
                    res.duration_seconds,
                    res.language.as_deref(),
                    "full",
                ),
            );
        }
        Err(e) => {
            let _ = app.emit(
                events::RETRANSCRIPTION_ERROR,
                events::retranscription_error_payload(&meeting_id, &e.to_string()),
            );
        }
    }

    result
}

/// Moved to `skjald-core` (the Processing screen needs it too).
pub(crate) use skjald_core::audio_files::find_audio_file;

/// Listens to the recording again for who is speaking and puts the voices on the new lines, so a
/// reprocessed meeting never keeps the old (or no) speakers. Voices named before are recognised by their
/// voice prints. Skipped when the voices come from the cloud (they were stored with the transcript) or
/// when the models are not on the device; a failure is logged and the transcript is kept as it is.
/// A Cloud job that came back without speakers (the service skips what it cannot do) is not skipped: the
/// voices are then found on this device, so a Cloud meeting is never left with nobody told apart.
async fn identify_speakers<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    if !super::diarization::is_diarization_models_ready() {
        return;
    }
    let Some(state) = app.try_state::<AppState>() else { return };
    let pool = state.db_manager.pool();
    if crate::cloud_run::processor_if_cloud(pool).await.is_some() {
        let (total, with_speakers): (i64, i64) = sqlx::query_as(
            "SELECT COUNT(*), COALESCE(SUM(speaker_id IS NOT NULL), 0) FROM transcripts WHERE meeting_id = ?",
        )
        .bind(meeting_id)
        .fetch_one(pool)
        .await
        .unwrap_or((0, 0));
        if cloud_told_speakers_apart(total, with_speakers) {
            return;
        }
        info!("The cloud told apart {} of {} lines for {}; finding the voices on this device", with_speakers, total, meeting_id);
        // Two Cloud jobs can finish close together and the device runs one diarization at a time: wait for the other
        // one (up to 30 minutes) instead of leaving this meeting without speakers.
        for _ in 0..900 {
            if !super::diarization::is_diarization_in_progress() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    }
    if let Err(e) = super::diarization::run_diarization_now(app, meeting_id).await {
        warn!("Could not identify the speakers after re-transcribing {}: {}", meeting_id, e);
    }
}

/// Whether a Cloud result already has its speakers: most lines told apart means the service did its part, a few (or none)
/// means it skipped the recording (too long) and the voices are found on this device.
fn cloud_told_speakers_apart(total_lines: i64, lines_with_speaker: i64) -> bool {
    lines_with_speaker > 0 && lines_with_speaker * 2 >= total_lines
}

/// Call once at startup. A Cloud job that finishes (a fresh recording, or "transcribe the rest") and came back with few or no
/// speakers (the service skips recordings it cannot take) gets its voices found on this device, so a Cloud meeting is never left
/// with nobody told apart. Device jobs are not touched: their speakers come from the pipeline that ran them.
pub fn listen_cloud_jobs<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Listener;
    let handle = app.clone();
    app.listen(events::RETRANSCRIPTION_COMPLETE, move |event| {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(event.payload()) else { return };
        if v.get("mode").and_then(|m| m.as_str()) != Some("rest") {
            return;
        }
        let Some(id) = v.get("meetingId").or_else(|| v.get("meeting_id")).and_then(|m| m.as_str()).map(str::to_owned) else { return };
        let app = handle.clone();
        tauri::async_runtime::spawn(async move {
            let Some(state) = app.try_state::<AppState>() else { return };
            if crate::cloud_run::processor_if_cloud(state.db_manager.pool()).await.is_none() {
                return;
            }
            identify_speakers(&app, &id).await;
            settle_cloud_meeting(&app, &id).await;
        });
    });
}

/// After a Cloud job and the speaker fallback: lets integrations know when the cloud gave no speakers (the job's own hook
/// leaves that to here, so the "transcription completed" webhook never goes out ahead of the speakers it is waiting for;
/// a second dispatch for the same meeting is a no-op), and deletes the meeting's throwaway mic/call audio once it has speakers.
/// With no speakers the audio is kept, so a later "Reprocess" can still split the call from the mic.
async fn settle_cloud_meeting<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    let Some(state) = app.try_state::<AppState>() else { return };
    let pool = state.db_manager.pool();
    let Ok(Some(meeting)) = crate::database::repositories::meeting::MeetingsRepository::get_meeting_metadata(pool, meeting_id).await else { return };
    crate::webhooks::dispatcher::dispatch_transcription_completed_webhook(pool, meeting_id, &meeting.diarization_status).await;
    if !crate::record_flow::cloud_process::meeting_has_speakers(pool, meeting_id).await {
        return;
    }
    let Some(folder_name) = meeting.folder_path.as_deref().and_then(|p| Path::new(p).file_name()).map(|n| n.to_string_lossy().to_string()) else { return };
    let Ok(app_data_dir) = app.path().app_data_dir() else { return };
    drop(super::transient_sink::TransientAudioGuard::new(super::transient_sink::transient_dir(&app_data_dir, &folder_name)));
}

/// Internal function to run retranscription
async fn run_retranscription<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
    meeting_folder_path: String,
    language: Option<String>,
    model: Option<String>,
    provider: Option<String>,
) -> Result<RetranscriptionResult> {
    let folder_path = PathBuf::from(&meeting_folder_path);
    let audio_path = find_audio_file(&folder_path)?;

    // Cloud (when chosen and connected) replaces decode, VAD and transcription, and also brings
    // a fresh outcome for the new transcript.
    if let Some(state) = app.try_state::<AppState>() {
        if let Some(processor) = crate::cloud_run::processor_if_cloud(state.db_manager.pool()).await {
            emit_progress(&app, &meeting_id, "transcribing", 10, "Sending the audio to Skjald Cloud...");
            let app_for_progress = app.clone();
            let id_for_progress = meeting_id.clone();
            let input = crate::record_flow::cloud_process::JobInput {
                audio_path: &audio_path,
                language: language.as_deref().filter(|l| !l.is_empty() && *l != "auto" && *l != "auto-translate"),
                watch: false,
                summary_language: None,
                vocabulary: Vec::new(),
                markers_ms: Vec::new(),
                speaker_count: crate::record_flow::cloud_process::expected_speaker_count(
                    state.db_manager.pool(),
                    &meeting_id,
                )
                .await,
                attendees: crate::record_flow::cloud_process::calendar_attendees(state.db_manager.pool(), &meeting_id).await,
            };
            let out = crate::record_flow::cloud_process::run_job(
                &processor,
                &input,
                None,
                std::sync::Arc::new(|| RETRANSCRIPTION_CANCELLED.load(Ordering::SeqCst)),
                std::time::Duration::from_secs(3),
                move |done, total| {
                    let pct = if total > 0.0 { 10 + ((done / total).min(1.0) * 70.0) as u32 } else { 10 };
                    emit_progress(&app_for_progress, &id_for_progress, "transcribing", pct, "Skjald Cloud is writing it up...");
                },
            )
            .await
            .map_err(|e| anyhow!("{e}"))?;
            emit_progress(&app, &meeting_id, "saving", 80, "Saving transcripts...");
            let segments = super::common::create_transcript_segments(&out.lines);
            let result = save_retranscription(&app, meeting_id.clone(), &folder_path, &audio_path, segments, out.duration_seconds, language).await?;
            // The new lines have no speakers yet: the cloud's voices, matched with the prints on this device.
            let remember = crate::voice_privacy::remember_voices(&app);
            if let Err(e) = super::cloud_speakers::apply(state.db_manager.pool(), remember, &meeting_id, &out.speaker_lines, &out.speakers).await {
                warn!("Could not store the cloud speakers for {}: {}", meeting_id, e);
            }
            if let Err(e) = crate::cloud_run::store_outcome(&app, state.db_manager.pool(), &meeting_id, &out.outcome).await {
                warn!("Could not store the cloud outcome for {}: {}", meeting_id, e);
            }
            return Ok(result);
        }
    }

    // Determine which provider to use (default to whisper)
    let batch_engine = BatchEngine::from_provider(provider.as_deref());

    info!(
        "Starting retranscription for meeting {} with language {:?}, model {:?}, provider {:?}",
        meeting_id, language, model, provider
    );

    // Emit progress: decoding
    emit_progress(&app, &meeting_id, "decoding", 5, "Decoding audio file...");

    // Check for cancellation
    if RETRANSCRIPTION_CANCELLED.load(Ordering::SeqCst) {
        return Err(anyhow!("Retranscription cancelled"));
    }

    // Decode the audio file (CPU-intensive, run in blocking task)
    let path_for_decode = audio_path.clone();
    let decoded = tokio::task::spawn_blocking(move || {
        decode_audio_file(&path_for_decode)
    })
    .await
    .map_err(|e| anyhow!("Decode task panicked: {}", e))??;
    let duration_seconds = decoded.duration_seconds;

    info!(
        "Decoded audio: {:.2}s, {}Hz, {} channels",
        duration_seconds, decoded.sample_rate, decoded.channels
    );

    emit_progress(&app, &meeting_id, "decoding", 15, "Converting audio format...");

    // Check for cancellation
    if RETRANSCRIPTION_CANCELLED.load(Ordering::SeqCst) {
        return Err(anyhow!("Retranscription cancelled"));
    }

    // Convert to 16kHz mono format (CPU-intensive, run in blocking task)
    let audio_samples = tokio::task::spawn_blocking(move || {
        decoded.to_whisper_format()
    })
    .await
    .map_err(|e| anyhow!("Resample task panicked: {}", e))?;
    info!("Converted to 16kHz mono format: {} samples", audio_samples.len());

    emit_progress(&app, &meeting_id, "vad", 20, "Detecting speech segments...");

    // Check for cancellation
    if RETRANSCRIPTION_CANCELLED.load(Ordering::SeqCst) {
        return Err(anyhow!("Retranscription cancelled"));
    }

    // Use VAD to find natural speech boundaries (same approach as live transcription)
    // IMPORTANT: Run VAD in a blocking task to avoid blocking the async runtime
    // For large files (35+ minutes), VAD processing can take several minutes
    let app_for_vad = app.clone();
    let meeting_id_for_vad = meeting_id.clone();

    let speech_segments = tokio::task::spawn_blocking(move || {
        get_speech_chunks_with_progress(
            &audio_samples,
            VAD_REDEMPTION_TIME_MS,
            |vad_progress, segments_found| {
                // Map VAD progress (0-100) to overall progress (20-25)
                let overall_progress = 20 + (vad_progress as f32 * 0.05) as u32;
                emit_progress(
                    &app_for_vad,
                    &meeting_id_for_vad,
                    "vad",
                    overall_progress,
                    &format!("Detecting speech segments... {}% ({} found)", vad_progress, segments_found),
                );

                // Return false to cancel if cancellation requested
                !RETRANSCRIPTION_CANCELLED.load(Ordering::SeqCst)
            },
        )
    })
    .await
    .map_err(|e| anyhow!("VAD task panicked: {}", e))?
    .map_err(|e| anyhow!("VAD processing failed: {}", e))?;

    let total_segments = speech_segments.len();
    info!("VAD detected {} speech segments (redemption_time={}ms)", total_segments, VAD_REDEMPTION_TIME_MS);

    // Diagnostic: log segment duration distribution
    if !speech_segments.is_empty() {
        let durations_ms: Vec<f64> = speech_segments.iter()
            .map(|s| s.end_timestamp_ms - s.start_timestamp_ms)
            .collect();
        let total_speech_ms: f64 = durations_ms.iter().sum();
        let avg_duration = total_speech_ms / durations_ms.len() as f64;
        let min_duration = durations_ms.iter().cloned().fold(f64::INFINITY, f64::min);
        let max_duration = durations_ms.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        info!(
            "VAD segment stats: avg={:.0}ms, min={:.0}ms, max={:.0}ms, total_speech={:.1}s/{:.1}s ({:.0}%)",
            avg_duration, min_duration, max_duration,
            total_speech_ms / 1000.0, duration_seconds,
            (total_speech_ms / 1000.0 / duration_seconds) * 100.0
        );
        // Log first 10 segments for detailed inspection
        for (i, seg) in speech_segments.iter().take(10).enumerate() {
            let dur = seg.end_timestamp_ms - seg.start_timestamp_ms;
            debug!("  Segment {}: {:.0}ms-{:.0}ms ({:.0}ms, {} samples)",
                i, seg.start_timestamp_ms, seg.end_timestamp_ms, dur, seg.samples.len());
        }
        if total_segments > 10 {
            debug!("  ... and {} more segments", total_segments - 10);
        }
    }

    if total_segments == 0 {
        warn!("No speech detected in audio");
        return Err(anyhow!("No speech detected in audio file"));
    }

    let transcribed = transcribe_vad_segments(
        &app,
        &meeting_id,
        &speech_segments,
        language.clone(),
        model.as_deref(),
        batch_engine,
    )
    .await?;
    let all_transcripts = transcribed.lines;

    // Check for cancellation
    if RETRANSCRIPTION_CANCELLED.load(Ordering::SeqCst) {
        return Err(anyhow!("Retranscription cancelled"));
    }

    emit_progress(&app, &meeting_id, "saving", 80, "Saving transcripts...");

    // Create transcript segments with proper timestamps from VAD
    let segments = create_scored_transcript_segments(&all_transcripts, &transcribed.scores);

    save_retranscription(&app, meeting_id, &folder_path, &audio_path, segments, duration_seconds, language).await
}

/// Replaces the meeting's transcript lines with `segments` in one transaction and rewrites the
/// files that mirror them. Shared by the on-device and the cloud retranscription.
async fn save_retranscription<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: String,
    folder_path: &Path,
    audio_path: &Path,
    segments: Vec<crate::api::TranscriptSegment>,
    duration_seconds: f64,
    language: Option<String>,
) -> Result<RetranscriptionResult> {
    // Save to database
    let app_state = app
        .try_state::<AppState>()
        .ok_or_else(|| anyhow!("App state not available"))?;

    // The core replaces the lines in one transaction and carries speaker assignments,
    // corrections and quote links onto the new lines that cover the same time. A bare
    // DELETE + INSERT here used to leave a re-transcribed meeting with no speakers.
    let rows: Vec<skjald_core::whisper::carry_over::Row> = segments
        .iter()
        .map(|s| skjald_core::whisper::carry_over::Row {
            id: s.id.clone(),
            text: s.text.clone(),
            timestamp: s.timestamp.clone(),
            start: s.audio_start_time.unwrap_or(0.0),
            end: s.audio_end_time.unwrap_or(0.0),
            confidence: s.confidence,
            uncertain_word: s.uncertain_word.clone(),
            uncertain_start: s.uncertain_start,
            uncertain_end: s.uncertain_end,
        })
        .collect();
    skjald_core::whisper::carry_over::replace_transcript(
        app_state.db_manager.pool(),
        &meeting_id,
        duration_seconds,
        &rows,
    )
    .await
    .map_err(|e| anyhow!("{e}"))?;

    info!(
        "Updated {} transcripts for meeting {} in transaction",
        segments.len(),
        meeting_id
    );

    // Write updated transcripts.json and metadata.json to the meeting folder
    emit_progress(app, &meeting_id, "saving", 90, "Writing transcript files...");

    if let Err(e) = write_transcripts_json(folder_path, &segments) {
        warn!("Failed to write transcripts.json: {}", e);
    }

    // Find audio filename for metadata
    let audio_filename = audio_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("audio.mp4")
        .to_string();

    if let Err(e) = write_retranscription_metadata(
        folder_path,
        &meeting_id,
        duration_seconds,
        &audio_filename,
    ) {
        warn!("Failed to update metadata.json: {}", e);
    }

    emit_progress(app, &meeting_id, "complete", 100, "Retranscription complete");

    Ok(RetranscriptionResult {
        meeting_id,
        segments_count: segments.len(),
        duration_seconds,
        language,
    })
}

/// What transcribing a set of speech segments produced: `(text, start_ms, end_ms)`
/// per non-empty segment (timestamps relative to the audio the segments were cut
/// from), and how sure the engine was of each line, keyed by `score_key(start_ms)`.
/// A line with no entry in `scores` has no known confidence.
pub(crate) struct TranscribedSegments {
    pub lines: Vec<(String, f64, f64)>,
    pub scores: ScoreMap,
}

/// Transcribes VAD speech segments with the chosen engine.
/// Shared by full retranscription and "Transcribe the rest". Reports progress
/// over 25-80 %.
pub(crate) async fn transcribe_vad_segments<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    speech_segments: &[crate::audio::vad::SpeechSegment],
    language: Option<String>,
    model: Option<&str>,
    batch_engine: BatchEngine,
) -> Result<TranscribedSegments> {
    emit_progress(app, meeting_id, "transcribing", 25, "Loading transcription engine...");

    // Initialize the appropriate engine once (not per-segment)
    let whisper_engine = if batch_engine == BatchEngine::Whisper {
        Some(get_or_init_whisper(app, model).await?)
    } else {
        None
    };
    let parakeet_engine = if batch_engine == BatchEngine::Parakeet {
        Some(get_or_init_parakeet(app, model).await?)
    } else {
        None
    };
    let hviske_engine = if batch_engine == BatchEngine::Hviske {
        Some(crate::hviske_engine::engine_for_batch(app, model).await?)
    } else {
        None
    };

    // Split very long segments at silence boundaries for better transcription quality.
    // Hard cuts at arbitrary sample positions lose words at boundaries. Instead, scan
    // for the lowest-energy window near the target split point and cut there.
    const MAX_SEGMENT_SAMPLES: usize = 25 * 16000; // 25 seconds at 16kHz

    let mut processable_segments: Vec<crate::audio::vad::SpeechSegment> = Vec::new();
    for segment in speech_segments {
        if segment.samples.len() > MAX_SEGMENT_SAMPLES {
            debug!(
                "Splitting large segment ({:.0}ms, {} samples) at silence boundaries",
                segment.end_timestamp_ms - segment.start_timestamp_ms,
                segment.samples.len()
            );

            let sub_segments = split_segment_at_silence(segment, MAX_SEGMENT_SAMPLES);
            debug!("Split into {} sub-segments", sub_segments.len());
            processable_segments.extend(sub_segments);
        } else {
            processable_segments.push(segment.clone());
        }
    }

    let processable_count = processable_segments.len();
    info!("Processing {} segments (after splitting)", processable_count);

    // Process each speech segment with progress updates
    let mut all_transcripts: Vec<(String, f64, f64)> = Vec::new(); // (text, start_ms, end_ms)
    let mut scores = ScoreMap::new();
    let mut total_confidence = 0.0f32;
    let mut scored_count = 0usize;

    for (i, segment) in processable_segments.iter().enumerate() {
        // Check for cancellation before each segment
        if RETRANSCRIPTION_CANCELLED.load(Ordering::SeqCst) {
            return Err(anyhow!("Retranscription cancelled"));
        }

        // Calculate progress (25% to 80% range for transcription)
        let progress = 25 + ((i as f32 / processable_count as f32) * 55.0) as u32;
        let segment_duration_sec = (segment.end_timestamp_ms - segment.start_timestamp_ms) / 1000.0;
        emit_progress(
            app,
            meeting_id,
            "transcribing",
            progress,
            &format!(
                "Transcribing segment {} of {} ({:.1}s)...",
                i + 1,
                processable_count,
                segment_duration_sec
            ),
        );

        // Skip very short segments (< 100ms of audio = 1600 samples at 16kHz)
        if segment.samples.len() < 1600 {
            debug!("Skipping short segment {} with {} samples", i, segment.samples.len());
            continue;
        }

        // Transcribe this segment
        let (text, line_confidence) = if batch_engine == BatchEngine::Hviske {
            // Danish only: the language argument cannot change that. No confidence scores.
            let engine = hviske_engine.as_ref().unwrap();
            let text = engine
                .transcribe(segment.samples.clone(), "da")
                .await
                .map_err(|e| anyhow!("hviske transcription failed on segment {}: {}", i, e))?;
            (text, None)
        } else if batch_engine == BatchEngine::Parakeet {
            let engine = parakeet_engine.as_ref().unwrap();
            engine
                .transcribe_audio_scored(segment.samples.clone())
                .await
                .map_err(|e| anyhow!("Parakeet transcription failed on segment {}: {}", i, e))?
        } else {
            let engine = whisper_engine.as_ref().unwrap();
            let scored = engine
                .transcribe_audio_scored(segment.samples.clone(), language.clone(), None)
                .await
                .map_err(|e| anyhow!("Whisper transcription failed on segment {}: {}", i, e))?;
            (scored.text, scored.confidence)
        };

        // Skip empty transcripts
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            debug!(
                "Segment {}/{}: {:.1}s, conf={}, text='{}'",
                i + 1, processable_count, segment_duration_sec,
                line_confidence.as_ref().map_or("N/A".to_string(), |c| format!("{:.2}", c.confidence)),
                if trimmed.len() > 80 { let mut end = 80; while !trimmed.is_char_boundary(end) { end -= 1; } &trimmed[..end] } else { trimmed }
            );
            if let Some(known) = line_confidence {
                total_confidence += known.confidence;
                scored_count += 1;
                scores.insert(score_key(segment.start_timestamp_ms), known);
            }
            all_transcripts.push((text, segment.start_timestamp_ms, segment.end_timestamp_ms));
        } else {
            debug!("Segment {}/{}: {:.1}s — empty transcription", i + 1, processable_count, segment_duration_sec);
        }
    }

    let transcribed_count = all_transcripts.len();
    let avg_confidence = if scored_count > 0 {
        format!("{:.2}", total_confidence / scored_count as f32)
    } else {
        "N/A".to_string()
    };

    info!(
        "Transcription complete: {} segments transcribed out of {}, avg confidence: {}",
        transcribed_count, processable_count, avg_confidence
    );

    Ok(TranscribedSegments { lines: all_transcripts, scores })
}

/// Emit progress event
pub(crate) fn emit_progress<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    stage: &str,
    progress: u32,
    message: &str,
) {
    let _ = app.emit(
        events::RETRANSCRIPTION_PROGRESS,
        events::retranscription_progress_payload(meeting_id, stage, progress, message),
    );
}

/// Get or initialize the Whisper engine, auto-loading the model if needed
/// If `requested_model` is provided, ensures that specific model is loaded
pub(crate) async fn get_or_init_whisper<R: Runtime>(
    app: &AppHandle<R>,
    requested_model: Option<&str>,
) -> Result<Arc<WhisperEngine>> {
    use crate::whisper_engine::commands::WHISPER_ENGINE;

    let engine = {
        let guard = WHISPER_ENGINE.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().cloned()
    };

    match engine {
        Some(e) => {
            // Determine which model to use
            let target_model = match requested_model {
                Some(model) => model.to_string(),
                None => get_configured_whisper_model(app).await?,
            };

            // Check if the correct model is already loaded
            let current_model = e.get_current_model().await;
            let needs_load = match &current_model {
                Some(loaded) => loaded != &target_model,
                None => true,
            };

            if needs_load {
                info!(
                    "Loading Whisper model '{}' (current: {:?})",
                    target_model, current_model
                );

                // Discover available models first (populates the internal cache)
                info!("Discovering available Whisper models...");
                if let Err(discover_err) = e.discover_models().await {
                    warn!("Error during model discovery (continuing anyway): {}", discover_err);
                }

                match e.load_model(&target_model).await {
                    Ok(_) => {
                        info!("Whisper model '{}' loaded successfully", target_model);
                        Ok(e)
                    }
                    Err(load_err) => {
                        error!("Failed to load Whisper model '{}': {}", target_model, load_err);
                        Err(anyhow!("Failed to load Whisper model '{}': {}", target_model, load_err))
                    }
                }
            } else {
                info!("Whisper model '{}' already loaded", target_model);
                Ok(e)
            }
        }
        None => Err(anyhow!("Whisper engine not initialized")),
    }
}

/// Get the configured Whisper model name from the database
async fn get_configured_whisper_model<R: Runtime>(app: &AppHandle<R>) -> Result<String> {
    debug!("Getting configured Whisper model from database...");

    let app_state = app
        .try_state::<AppState>()
        .ok_or_else(|| {
            error!("App state not available");
            anyhow!("App state not available")
        })?;

    debug!("Querying transcript_settings table...");

    // Query the transcript settings from the database - get both provider and model
    let result: Option<(String, String)> = sqlx::query_as(
        "SELECT provider, model FROM transcript_settings WHERE id = '1'"
    )
    .fetch_optional(app_state.db_manager.pool())
    .await
    .map_err(|e| {
        error!("Failed to query transcript config: {}", e);
        anyhow!("Failed to query transcript config: {}", e)
    })?;

    match result {
        Some((provider, model)) => {
            info!("Found transcript config: provider={}, model={}", provider, model);

            // Check if provider is Whisper-based
            if provider == "localWhisper" || provider == "whisper" {
                Ok(model)
            } else {
                error!("Retranscription requires Whisper provider, but configured provider is: {}", provider);
                Err(anyhow!("Retranscription requires Whisper. Current provider '{}' does not support retranscription with language selection.", provider))
            }
        },
        None => {
            // Default to configured Whisper model if no config exists
            warn!("No transcript config found, using default model '{}'", DEFAULT_WHISPER_MODEL);
            Ok(DEFAULT_WHISPER_MODEL.to_string())
        }
    }
}

/// Get or initialize the Parakeet engine, auto-loading the model if needed
pub(crate) async fn get_or_init_parakeet<R: Runtime>(
    app: &AppHandle<R>,
    requested_model: Option<&str>,
) -> Result<Arc<ParakeetEngine>> {
    use crate::parakeet_engine::commands::PARAKEET_ENGINE;

    let engine = {
        let guard = PARAKEET_ENGINE.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().cloned()
    };

    match engine {
        Some(e) => {
            // Determine which model to use
            let target_model = match requested_model {
                Some(model) => model.to_string(),
                None => get_configured_parakeet_model(app).await?,
            };

            // Check if the correct model is already loaded
            let current_model = e.get_current_model().await;
            let needs_load = match &current_model {
                Some(loaded) => loaded != &target_model,
                None => true,
            };

            if needs_load {
                info!(
                    "Loading Parakeet model '{}' (current: {:?})",
                    target_model, current_model
                );

                // Discover available models first
                info!("Discovering available Parakeet models...");
                if let Err(discover_err) = e.discover_models().await {
                    warn!("Error during Parakeet model discovery (continuing anyway): {}", discover_err);
                }

                match e.load_model(&target_model).await {
                    Ok(_) => {
                        info!("Parakeet model '{}' loaded successfully", target_model);
                        Ok(e)
                    }
                    Err(load_err) => {
                        error!("Failed to load Parakeet model '{}': {}", target_model, load_err);
                        Err(anyhow!("Failed to load Parakeet model '{}': {}", target_model, load_err))
                    }
                }
            } else {
                info!("Parakeet model '{}' already loaded", target_model);
                Ok(e)
            }
        }
        None => Err(anyhow!("Parakeet engine not initialized")),
    }
}

/// Get the configured Parakeet model name from the database
async fn get_configured_parakeet_model<R: Runtime>(app: &AppHandle<R>) -> Result<String> {
    debug!("Getting configured Parakeet model from database...");

    let app_state = app
        .try_state::<AppState>()
        .ok_or_else(|| {
            error!("App state not available");
            anyhow!("App state not available")
        })?;

    // Query the transcript settings from the database
    let result: Option<(String, String)> = sqlx::query_as(
        "SELECT provider, model FROM transcript_settings WHERE id = '1'"
    )
    .fetch_optional(app_state.db_manager.pool())
    .await
    .map_err(|e| {
        error!("Failed to query transcript config: {}", e);
        anyhow!("Failed to query transcript config: {}", e)
    })?;

    match result {
        Some((provider, model)) => {
            info!("Found transcript config: provider={}, model={}", provider, model);

            if provider == "parakeet" {
                Ok(model)
            } else {
                // Default to configured Parakeet model
                warn!("Configured provider is not Parakeet, using default model");
                Ok(DEFAULT_PARAKEET_MODEL.to_string())
            }
        },
        None => {
            // Default to configured Parakeet model if no config exists
            warn!("No transcript config found, using default Parakeet model");
            Ok(DEFAULT_PARAKEET_MODEL.to_string())
        }
    }
}

/// Write or update metadata.json for retranscription (preserves existing fields, adds retranscribed_at)
fn write_retranscription_metadata(
    folder: &Path,
    meeting_id: &str,
    duration_seconds: f64,
    audio_filename: &str,
) -> Result<()> {
    let metadata_path = folder.join("metadata.json");
    let temp_path = folder.join(".metadata.json.tmp");
    let now = chrono::Utc::now().to_rfc3339();

    // Try to read existing metadata and update it
    let json = if metadata_path.exists() {
        let existing = std::fs::read_to_string(&metadata_path)?;
        let mut value: serde_json::Value = serde_json::from_str(&existing)?;
        if let Some(obj) = value.as_object_mut() {
            obj.insert("duration_seconds".to_string(), serde_json::json!(duration_seconds));
            obj.insert("retranscribed_at".to_string(), serde_json::json!(now));
            obj.insert("status".to_string(), serde_json::json!("completed"));
            obj.insert("transcript_file".to_string(), serde_json::json!("transcripts.json"));
            obj.remove("detected_summary_language");
        }
        value
    } else {
        serde_json::json!({
            "version": "1.0",
            "meeting_id": meeting_id,
            "created_at": now,
            "completed_at": now,
            "retranscribed_at": now,
            "duration_seconds": duration_seconds,
            "audio_file": audio_filename,
            "transcript_file": "transcripts.json",
            "status": "completed",
            "source": "retranscription"
        })
    };

    let json_string = serde_json::to_string_pretty(&json)?;
    std::fs::write(&temp_path, &json_string)?;
    std::fs::rename(&temp_path, &metadata_path)?;

    info!("Wrote metadata.json to {}", metadata_path.display());
    Ok(())
}

// Tauri commands

/// Response when retranscription is started
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetranscriptionStarted {
    pub meeting_id: String,
    pub message: String,
}

// Start retranscription
#[tauri::command]
pub async fn start_retranscription_command<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
    meeting_folder_path: String,
    language: Option<String>,
    model: Option<String>,
    provider: Option<String>,
) -> Result<RetranscriptionStarted, String> {

    // Check if retranscription is already in progress (guard will be acquired in start_retranscription)
    if RETRANSCRIPTION_IN_PROGRESS.load(Ordering::SeqCst) {
        return Err("Retranscription already in progress".to_string());
    }

    // Clone values for the spawned task
    let meeting_id_clone = meeting_id.clone();

    // Spawn the retranscription in a background task
    tauri::async_runtime::spawn(async move {
        let result = start_retranscription(
            app,
            meeting_id_clone,
            meeting_folder_path,
            language,
            model,
            provider,
        )
        .await;

        // Errors are already emitted as events in start_retranscription
        // so we just log here for debugging
        if let Err(e) = result {
            error!("Retranscription failed: {}", e);
        }
    });

    Ok(RetranscriptionStarted {
        meeting_id,
        message: "Retranscription started".to_string(),
    })
}

#[tauri::command]
pub async fn cancel_retranscription_command() -> Result<(), String> {
    if !is_retranscription_in_progress() {
        return Err("No retranscription in progress".to_string());
    }
    cancel_retranscription();
    Ok(())
}

#[tauri::command]
pub async fn is_retranscription_in_progress_command() -> bool {
    is_retranscription_in_progress()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::common::create_transcript_segments;

    #[test]
    fn a_cloud_result_with_few_or_no_speakers_is_not_taken_as_done() {
        assert!(!cloud_told_speakers_apart(120, 0), "the service skipped a recording over its limit");
        assert!(!cloud_told_speakers_apart(120, 10), "a few lines are not a told-apart meeting");
        assert!(cloud_told_speakers_apart(120, 60));
        assert!(cloud_told_speakers_apart(120, 120));
        assert!(!cloud_told_speakers_apart(0, 0), "no lines, nothing told apart");
    }

    use crate::audio::constants::AUDIO_EXTENSIONS;

    #[test]
    fn test_create_transcript_segments_empty() {
        let transcripts: Vec<(String, f64, f64)> = vec![];
        let segments = create_transcript_segments(&transcripts);
        assert!(segments.is_empty());
    }

    #[test]
    fn test_create_transcript_segments_single() {
        let transcripts = vec![
            ("Hello world".to_string(), 0.0, 1500.0), // 0-1.5 seconds
        ];
        let segments = create_transcript_segments(&transcripts);

        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].text, "Hello world");
        assert_eq!(segments[0].audio_start_time, Some(0.0));
        assert_eq!(segments[0].audio_end_time, Some(1.5));
        assert_eq!(segments[0].duration, Some(1.5));
    }

    #[test]
    fn test_create_transcript_segments_multiple() {
        let transcripts = vec![
            ("First segment".to_string(), 0.0, 2000.0),      // 0-2 seconds
            ("Second segment".to_string(), 3000.0, 5000.0),  // 3-5 seconds
            ("Third segment".to_string(), 6500.0, 8000.0),   // 6.5-8 seconds
        ];
        let segments = create_transcript_segments(&transcripts);

        assert_eq!(segments.len(), 3);

        // First segment
        assert_eq!(segments[0].text, "First segment");
        assert_eq!(segments[0].audio_start_time, Some(0.0));
        assert_eq!(segments[0].audio_end_time, Some(2.0));
        assert_eq!(segments[0].duration, Some(2.0));

        // Second segment
        assert_eq!(segments[1].text, "Second segment");
        assert_eq!(segments[1].audio_start_time, Some(3.0));
        assert_eq!(segments[1].audio_end_time, Some(5.0));
        assert_eq!(segments[1].duration, Some(2.0));

        // Third segment
        assert_eq!(segments[2].text, "Third segment");
        assert_eq!(segments[2].audio_start_time, Some(6.5));
        assert_eq!(segments[2].audio_end_time, Some(8.0));
        assert_eq!(segments[2].duration, Some(1.5));
    }

    #[test]
    fn test_create_transcript_segments_trims_whitespace() {
        let transcripts = vec![
            ("  Hello with spaces  ".to_string(), 0.0, 1000.0),
        ];
        let segments = create_transcript_segments(&transcripts);

        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].text, "Hello with spaces");
    }

    #[test]
    fn test_create_transcript_segments_generates_unique_ids() {
        let transcripts = vec![
            ("Segment one".to_string(), 0.0, 1000.0),
            ("Segment two".to_string(), 1000.0, 2000.0),
        ];
        let segments = create_transcript_segments(&transcripts);

        assert_eq!(segments.len(), 2);
        assert_ne!(segments[0].id, segments[1].id);
        assert!(segments[0].id.starts_with("transcript-"));
        assert!(segments[1].id.starts_with("transcript-"));
    }

    #[test]
    fn test_cancellation_flag() {
        // Reset flag to known state
        RETRANSCRIPTION_CANCELLED.store(false, Ordering::SeqCst);
        RETRANSCRIPTION_IN_PROGRESS.store(false, Ordering::SeqCst);

        assert!(!is_retranscription_in_progress());

        // Test cancellation
        cancel_retranscription();
        assert!(RETRANSCRIPTION_CANCELLED.load(Ordering::SeqCst));

        // Reset for other tests
        RETRANSCRIPTION_CANCELLED.store(false, Ordering::SeqCst);
    }

    #[test]
    fn test_vad_redemption_time_constant() {
        // Batch processing uses 2000ms to bridge natural pauses in full-file VAD
        assert_eq!(VAD_REDEMPTION_TIME_MS, 2000);
    }

    #[test]
    fn test_find_audio_file_common_candidates() {
        let dir = tempfile::tempdir().unwrap();

        // No audio file → error
        assert!(find_audio_file(dir.path()).is_err());

        // Create audio.mp4 — should be found first
        std::fs::write(dir.path().join("audio.mp4"), b"fake").unwrap();
        let found = find_audio_file(dir.path()).unwrap();
        assert_eq!(found.file_name().unwrap(), "audio.mp4");
    }

    #[test]
    fn test_find_audio_file_non_mp4_extensions() {
        let dir = tempfile::tempdir().unwrap();

        // Create audio.wav (imported as .wav, not .mp4)
        std::fs::write(dir.path().join("audio.wav"), b"fake").unwrap();
        let found = find_audio_file(dir.path()).unwrap();
        assert_eq!(found.file_name().unwrap(), "audio.wav");
    }

    #[test]
    fn test_find_audio_file_fallback_scan() {
        let dir = tempfile::tempdir().unwrap();

        // Create a file with an audio extension but non-standard name
        std::fs::write(dir.path().join("my_recording.flac"), b"fake").unwrap();
        // Also add a non-audio file that should be ignored
        std::fs::write(dir.path().join("notes.txt"), b"text").unwrap();

        let found = find_audio_file(dir.path()).unwrap();
        assert_eq!(found.file_name().unwrap(), "my_recording.flac");
    }

    #[test]
    fn test_find_audio_file_priority_order() {
        let dir = tempfile::tempdir().unwrap();

        // Create both audio.m4a and audio.mp4 — mp4 should win (listed first in candidates)
        std::fs::write(dir.path().join("audio.m4a"), b"fake").unwrap();
        std::fs::write(dir.path().join("audio.mp4"), b"fake").unwrap();
        let found = find_audio_file(dir.path()).unwrap();
        assert_eq!(found.file_name().unwrap(), "audio.mp4");
    }

    #[test]
    fn test_find_audio_file_empty_folder() {
        let dir = tempfile::tempdir().unwrap();
        let result = find_audio_file(dir.path());
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("No audio file found"));
    }

    #[test]
    fn test_find_audio_file_nonexistent_folder() {
        let result = find_audio_file(Path::new("/nonexistent/path/12345"));
        assert!(result.is_err());
    }

    #[test]
    fn test_audio_extensions_constant() {
        // Verify all expected formats are covered
        assert!(AUDIO_EXTENSIONS.contains(&"mp4"));
        assert!(AUDIO_EXTENSIONS.contains(&"m4a"));
        assert!(AUDIO_EXTENSIONS.contains(&"wav"));
        assert!(AUDIO_EXTENSIONS.contains(&"mp3"));
        assert!(AUDIO_EXTENSIONS.contains(&"flac"));
        assert!(AUDIO_EXTENSIONS.contains(&"ogg"));
        assert!(AUDIO_EXTENSIONS.contains(&"aac"));
        // FFmpeg-backed formats
        assert!(AUDIO_EXTENSIONS.contains(&"mkv"));
        assert!(AUDIO_EXTENSIONS.contains(&"webm"));
        assert!(AUDIO_EXTENSIONS.contains(&"wma"));
        // Non-audio formats
        assert!(!AUDIO_EXTENSIONS.contains(&"txt"));
        assert!(!AUDIO_EXTENSIONS.contains(&"pdf"));
    }

    #[test]
    fn retranscription_metadata_replaces_stale_duration_without_losing_existing_fields() {
        let dir = tempfile::tempdir().unwrap();
        let metadata_path = dir.path().join("metadata.json");
        std::fs::write(
            &metadata_path,
            serde_json::to_string_pretty(&serde_json::json!({
                "meeting_id": "existing-meeting",
                "duration_seconds": 2523.2,
                "audio_file": "recording.m4a",
                "summary_language": "fr",
                "detected_summary_language": "en",
                "custom_field": "preserve me"
            }))
            .unwrap(),
        )
        .unwrap();

        write_retranscription_metadata(
            dir.path(),
            "ignored-for-existing-metadata",
            5046.4,
            "recording.m4a",
        )
        .unwrap();

        let metadata: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(metadata_path).unwrap()).unwrap();
        assert_eq!(metadata["duration_seconds"], 5046.4);
        assert_eq!(metadata["meeting_id"], "existing-meeting");
        assert_eq!(metadata["audio_file"], "recording.m4a");
        assert_eq!(metadata["summary_language"], "fr");
        assert_eq!(metadata["custom_field"], "preserve me");
        assert!(metadata.get("detected_summary_language").is_none());
    }
}
