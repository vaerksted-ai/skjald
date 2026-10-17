// audio/transcription/worker.rs
//
// Parallel transcription worker pool and chunk processing logic.

use super::confidence::{self, LineConfidence};
use super::engine::TranscriptionEngine;
use super::provider::TranscriptionError;
use crate::audio::AudioChunk;
use crate::dictionary;
use crate::state::AppState;
use log::{error, info, warn};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Once};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager, Runtime};

// Sequence counter for transcript updates
static SEQUENCE_COUNTER: AtomicU64 = AtomicU64::new(0);

// Parakeet has no initial_prompt/hotword mechanism, so shared-dictionary vocabulary is
// silently unused for it. Warn once per process so this isn't a silent no-op, without
// spamming the log on every chunk.
static PARAKEET_PROMPT_UNSUPPORTED_WARNED: Once = Once::new();

// Speech detection flag - reset per recording session
static SPEECH_DETECTED_EMITTED: AtomicBool = AtomicBool::new(false);

// ---- The drain: transcribing what is still queued once the recording has stopped ----
//
// Chunks are VAD speech bursts and whisper pads each one to a 30 s window, so on a machine
// without a GPU every chunk costs about the same (~35 s for large-v3-turbo on an Intel Mac)
// however short it is. Stop waits for the queue to empty, so these are shared with the
// frontend: progress while it drains, and a way to give up on it.

/// Set by `skip_pending_transcription`: stop transcribing what is queued. An `Arc` because
/// whisper polls it through a raw pointer for the length of the encode it is aborting.
static TRANSCRIPTION_SKIP: Lazy<Arc<AtomicBool>> = Lazy::new(|| Arc::new(AtomicBool::new(false)));
/// The recording has stopped and no more chunks are coming; only then is there a drain to skip.
static DRAIN_STARTED: AtomicBool = AtomicBool::new(false);
static CHUNKS_QUEUED: Lazy<Arc<AtomicU64>> = Lazy::new(|| Arc::new(AtomicU64::new(0)));
static CHUNKS_COMPLETED: Lazy<Arc<AtomicU64>> = Lazy::new(|| Arc::new(AtomicU64::new(0)));
static CHUNKS_SKIPPED: AtomicU64 = AtomicU64::new(0);

/// iOS only: how many chunks may wait for transcription at once. While the app is in the background
/// Whisper cannot run (no GPU there), so a long recording on a locked screen would otherwise
/// pile every chunk up in memory until the system kills the app and the audio with it. Chunks
/// beyond this are not queued: the audio is still recorded, the session shows as partly
/// transcribed, and "Transcribe the rest" fills the gap.
#[cfg(target_os = "ios")]
const MAX_PENDING_CHUNKS: u64 = 30;

/// Whether the backlog is full: `queued` chunks handed to the worker, `completed` done.
#[cfg(any(target_os = "ios", test))]
fn backlog_is_full(queued: u64, completed: u64, max_pending: u64) -> bool {
    queued.saturating_sub(completed) >= max_pending
}

/// Chunks left out of the queue because the backlog was full (see `MAX_PENDING_CHUNKS`).
#[cfg(target_os = "ios")]
static CHUNKS_DEFERRED: AtomicU64 = AtomicU64::new(0);
/// `transcription-falling-behind` is sent once per recording.
static FALLING_BEHIND_WARNED: AtomicBool = AtomicBool::new(false);
/// Queued speech that would take longer than this to transcribe means live transcription
/// has stopped being live.
const FALLING_BEHIND_SECS: f64 = 30.0;

// ---- Merging queued chunks into one whisper call ----
//
// Whisper encodes a fixed 30 s window whatever the audio's length, so a 1 s clip costs as much
// as a 25 s one. Chunks that are already waiting when the worker gets to them are therefore
// transcribed together, up to one window. Nothing is ever held back to wait for a partner: with
// an empty queue (a GPU keeping up) a chunk goes through alone, exactly as before.

/// Speech (plus the silence between segments) that goes into one call; a little under the window.
const MERGE_MAX_SECS: f64 = 28.0;
/// Silence put between merged segments so whisper still hears separate utterances.
const MERGE_GAP_SECS: f64 = 0.3;
/// Segments further apart than this are different turns of the conversation and keep their own row.
const MERGE_MAX_PAUSE_SECS: f64 = 4.0;

/// What merging looks at of a queued chunk.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    start: f64,
    secs: f64,
    sample_rate: u32,
}

fn chunk_secs(chunk: &AudioChunk) -> f64 {
    chunk.data.len() as f64 / chunk.sample_rate.max(1) as f64
}

fn spans_of(pending: &VecDeque<AudioChunk>) -> Vec<Span> {
    pending
        .iter()
        .map(|c| Span { start: c.timestamp, secs: chunk_secs(c), sample_rate: c.sample_rate })
        .collect()
}

/// How many chunks from the front of `spans` go into the next whisper call (0 for none).
fn merge_len(spans: &[Span]) -> usize {
    let Some(first) = spans.first() else { return 0 };
    let mut total = first.secs;
    let mut end = first.start + first.secs;
    let mut count = 1;
    for next in &spans[1..] {
        let with_next = total + MERGE_GAP_SECS + next.secs;
        if next.sample_rate != first.sample_rate
            || next.start - end > MERGE_MAX_PAUSE_SECS
            || with_next > MERGE_MAX_SECS
        {
            break;
        }
        total = with_next;
        end = next.start + next.secs;
        count += 1;
    }
    count
}

/// How many whisper calls it takes to clear `spans`.
fn merged_call_count(mut spans: &[Span]) -> usize {
    let mut calls = 0;
    while !spans.is_empty() {
        spans = &spans[merge_len(spans)..];
        calls += 1;
    }
    calls
}

/// One chunk out of several, at the first one's timestamp, with a short silence between them.
fn merge_chunks(batch: Vec<AudioChunk>) -> Option<AudioChunk> {
    let mut chunks = batch.into_iter();
    let mut merged = chunks.next()?;
    let gap = vec![0.0f32; (MERGE_GAP_SECS * merged.sample_rate as f64) as usize];
    for next in chunks {
        merged.data.extend_from_slice(&gap);
        merged.data.extend_from_slice(&next.data);
    }
    Some(merged)
}

/// How many chunks the worker has finished with so far, transcribed or skipped.
pub fn transcription_chunks_completed() -> u64 {
    CHUNKS_COMPLETED.load(Ordering::SeqCst)
}

/// Stop transcribing the chunks still queued after a stop. The chunk in flight is aborted
/// mid-encode, so the stop finishes within a second or two. Returns how many chunks were
/// still unfinished, or an error while the recording is still running (skipping then would
/// silently drop the live transcript).
pub fn skip_pending_transcription() -> Result<u64, &'static str> {
    if !DRAIN_STARTED.load(Ordering::SeqCst) {
        return Err("The recording is still running; there is no transcription backlog to skip");
    }
    let pending = CHUNKS_QUEUED
        .load(Ordering::SeqCst)
        .saturating_sub(CHUNKS_COMPLETED.load(Ordering::SeqCst));
    TRANSCRIPTION_SKIP.store(true, Ordering::SeqCst);
    info!("⏭️ Skipping transcription of {} unfinished chunk(s)", pending);
    Ok(pending)
}

fn emit_transcription_progress<R: Runtime>(
    app: &AppHandle<R>,
    worker_id: usize,
    completed: u64,
    queued: u64,
    avg_chunk_ms: Option<u64>,
) {
    let progress_percentage = if queued > 0 {
        (completed as f64 / queued as f64 * 100.0) as u32
    } else {
        100
    };

    let _ = app.emit("transcription-progress", serde_json::json!({
        "worker_id": worker_id,
        "chunks_completed": completed,
        "chunks_queued": queued,
        "progress_percentage": progress_percentage,
        "message": format!("Worker {} processing... ({}/{})", worker_id, completed, queued),
        "avg_chunk_ms": avg_chunk_ms,
        "chunks_skipped": CHUNKS_SKIPPED.load(Ordering::SeqCst),
    }));
}

/// Reset the speech detected flag for a new recording session
pub fn reset_speech_detected_flag() {
    SPEECH_DETECTED_EMITTED.store(false, Ordering::SeqCst);
    info!("🔍 SPEECH_DETECTED_EMITTED reset to: {}", SPEECH_DETECTED_EMITTED.load(Ordering::SeqCst));
}

/// Returns true if the transcript text is non-trivial and should be emitted.
/// Filters empty/whitespace-only text; no confidence gating is applied.
fn should_emit_transcript(text: &str) -> bool {
    !text.trim().is_empty()
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TranscriptUpdate {
    pub text: String,
    pub timestamp: String, // Wall-clock time for reference (e.g., "14:30:05")
    pub source: String,
    pub sequence_id: u64,
    pub chunk_start_time: f64, // Legacy field, kept for compatibility
    pub is_partial: bool,
    /// 0..1 from the engine's own word probabilities; null when the engine gave none.
    pub confidence: Option<f32>,
    /// The word the engine was least sure of, and where it stands in `text`
    /// (Unicode scalar offsets, end exclusive).
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
    // NEW: Recording-relative timestamps for playback sync
    pub audio_start_time: f64, // Seconds from recording start (e.g., 125.3)
    pub audio_end_time: f64,   // Seconds from recording start (e.g., 128.6)
    pub duration: f64,          // Segment duration in seconds (e.g., 3.3)
}

// NOTE: get_transcript_history and get_recording_meeting_name functions
// have been moved to recording_commands.rs where they have access to RECORDING_MANAGER

/// Optimized parallel transcription task ensuring ZERO chunk loss
pub fn start_transcription_task<R: Runtime>(
    app: AppHandle<R>,
    transcription_receiver: tokio::sync::mpsc::UnboundedReceiver<AudioChunk>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        info!("🚀 Starting optimized parallel transcription task - guaranteeing zero chunk loss");

        TRANSCRIPTION_SKIP.store(false, Ordering::SeqCst);
        confidence::live_reset();
        DRAIN_STARTED.store(false, Ordering::SeqCst);
        CHUNKS_SKIPPED.store(0, Ordering::SeqCst);
        #[cfg(target_os = "ios")]
        CHUNKS_DEFERRED.store(0, Ordering::SeqCst);
        FALLING_BEHIND_WARNED.store(false, Ordering::SeqCst);
        CHUNKS_QUEUED.store(0, Ordering::SeqCst);
        CHUNKS_COMPLETED.store(0, Ordering::SeqCst);
        // A new session: forget why the previous one stopped early.
        crate::record_flow::failure::reset();

        // Initialize transcription engine (Whisper or Parakeet based on config)
        let transcription_engine = match super::engine::get_or_init_transcription_engine(&app).await {
            Ok(engine) => engine,
            Err(e) => {
                error!("Failed to initialize transcription engine: {}", e);
                crate::record_flow::failure::record_engine_unavailable(&e.to_string());
                let _ = app.emit("transcription-error", serde_json::json!({
                    "error": e,
                    "userMessage": "Recording failed: Unable to initialize speech recognition. Please check your model settings.",
                    "actionable": true,
                    "phase": "active"
                }));
                return;
            }
        };

        // Create parallel workers for faster processing while preserving ALL chunks
        const NUM_WORKERS: usize = 1; // Serial processing ensures transcripts emit in chronological order
        let (work_sender, work_receiver) = tokio::sync::mpsc::unbounded_channel::<AudioChunk>();
        let work_receiver = Arc::new(tokio::sync::Mutex::new(work_receiver));

        // Track completion: AtomicU64 for chunks queued, AtomicU64 for chunks completed
        let chunks_queued = CHUNKS_QUEUED.clone();
        let chunks_completed = CHUNKS_COMPLETED.clone();
        let input_finished = Arc::new(AtomicBool::new(false));

        // Shared-dictionary prompt: refreshed periodically (rather than once at task start)
        // so a dictation session run mid-meeting can still improve this meeting's remaining
        // transcription. Read side of the shared vocabulary store.
        let dictionary_pool = app
            .try_state::<AppState>()
            .map(|s| s.db_manager.pool().clone());
        let initial_prompt: Arc<tokio::sync::RwLock<Option<String>>> =
            Arc::new(tokio::sync::RwLock::new(None));

        if let Some(pool) = dictionary_pool {
            let initial_prompt_clone = initial_prompt.clone();
            let input_finished_clone = input_finished.clone();
            tokio::spawn(async move {
                loop {
                    let prompt = dictionary::build_initial_prompt(&pool).await;
                    *initial_prompt_clone.write().await = prompt;

                    if input_finished_clone.load(Ordering::SeqCst) {
                        break;
                    }
                    tokio::time::sleep(tokio::time::Duration::from_secs(90)).await;
                }
            });
        }

        info!("📊 Starting {} transcription worker{} (serial mode for ordered emission)", NUM_WORKERS, if NUM_WORKERS == 1 { "" } else { "s" });

        // Spawn worker tasks
        let mut worker_handles = Vec::new();
        for worker_id in 0..NUM_WORKERS {
            let engine_clone = match &transcription_engine {
                TranscriptionEngine::Whisper(e) => TranscriptionEngine::Whisper(e.clone()),
                TranscriptionEngine::Parakeet(e) => TranscriptionEngine::Parakeet(e.clone()),
                TranscriptionEngine::Provider(p) => TranscriptionEngine::Provider(p.clone()),
            };
            let app_clone = app.clone();
            let work_receiver_clone = work_receiver.clone();
            let chunks_completed_clone = chunks_completed.clone();
            let input_finished_clone = input_finished.clone();
            let chunks_queued_clone = chunks_queued.clone();
            let initial_prompt_clone = initial_prompt.clone();

            let worker_handle = tokio::spawn(async move {
                info!("👷 Worker {} started", worker_id);

                // PRE-VALIDATE model state to avoid repeated async calls per chunk
                let initial_model_loaded = engine_clone.is_model_loaded().await;
                let current_model = engine_clone
                    .get_current_model()
                    .await
                    .unwrap_or_else(|| "unknown".to_string());

                let engine_name = engine_clone.provider_name();

                if initial_model_loaded {
                    info!(
                        "✅ Worker {} pre-validation: {} model '{}' is loaded and ready",
                        worker_id, engine_name, current_model
                    );
                } else {
                    warn!("⚠️ Worker {} pre-validation: {} model not loaded - chunks may be skipped", worker_id, engine_name);
                }

                // Wall time spent on whisper calls that ran to completion, for the queue-drain estimate
                let mut processing_ms_total: u64 = 0;
                let mut calls_timed: u64 = 0;
                let abort_flag = TRANSCRIPTION_SKIP.clone();
                // Chunks taken off the channel but not transcribed yet. Only Whisper pays a fixed
                // window per call, so only it merges them (see `merge_len`). Holding them here rather
                // than in the channel is fine while NUM_WORKERS is 1.
                let merge_enabled = matches!(engine_clone, TranscriptionEngine::Whisper(_));
                let mut pending: VecDeque<AudioChunk> = VecDeque::new();

                loop {
                    // The next chunk to process, or several that share one call
                    let batch: Vec<AudioChunk> = {
                        let mut receiver = work_receiver_clone.lock().await;
                        if pending.is_empty() {
                            if let Some(chunk) = receiver.recv().await {
                                pending.push_back(chunk);
                            }
                        }
                        while let Ok(chunk) = receiver.try_recv() {
                            pending.push_back(chunk);
                        }
                        let take = if merge_enabled {
                            merge_len(&spans_of(&pending))
                        } else {
                            pending.len().min(1)
                        };
                        pending.drain(..take).collect()
                    };
                    // Every chunk in the batch is counted as done when it is
                    let batch_size = batch.len() as u64;
                    let span_end = batch.last().map(|c| c.timestamp + chunk_secs(c));
                    let chunk = merge_chunks(batch);

                    match chunk {
                        Some(chunk) => {
                            // "Skip transcription" was pressed: count the rest as done, untranscribed
                            if abort_flag.load(Ordering::SeqCst) {
                                CHUNKS_SKIPPED.fetch_add(batch_size, Ordering::SeqCst);
                                let completed = chunks_completed_clone.fetch_add(batch_size, Ordering::SeqCst) + batch_size;
                                emit_transcription_progress(
                                    &app_clone,
                                    worker_id,
                                    completed,
                                    chunks_queued_clone.load(Ordering::SeqCst),
                                    (calls_timed > 0).then(|| processing_ms_total / calls_timed),
                                );
                                continue;
                            }

                            // PERFORMANCE OPTIMIZATION: Reduce logging in hot path
                            // Only log every 10th chunk per worker to reduce I/O overhead
                            let should_log_this_chunk = chunk.chunk_id % 10 == 0;

                            if should_log_this_chunk || batch_size > 1 {
                                info!(
                                    "👷 Worker {} processing chunk {}{} with {} samples",
                                    worker_id,
                                    chunk.chunk_id,
                                    if batch_size > 1 { format!(" and {} more queued after it, in one pass", batch_size - 1) } else { String::new() },
                                    chunk.data.len()
                                );
                            }

                            // Check if model is still loaded before processing
                            if !engine_clone.is_model_loaded().await {
                                warn!("⚠️ Worker {}: Model unloaded, but continuing to preserve chunk {}", worker_id, chunk.chunk_id);
                                // Still count as completed even if we can't process
                                chunks_completed_clone.fetch_add(batch_size, Ordering::SeqCst);
                                continue;
                            }

                            let chunk_timestamp = chunk.timestamp;
                            // Merged segments drop the silence between them, so the row spans the recording time instead
                            let chunk_duration = match span_end {
                                Some(end) if batch_size > 1 => end - chunk_timestamp,
                                _ => chunk.data.len() as f64 / chunk.sample_rate as f64,
                            };

                            // Transcribe with provider-agnostic approach
                            let prompt_snapshot = initial_prompt_clone.read().await.clone();
                            let mut started: Instant;
                            let defer = defers_in_background(&engine_clone);
                            let mut deferred_once = false;
                            let mut chunk_slot = Some(chunk);
                            let outcome = loop {
                                if defer {
                                    wait_for_foreground(&abort_flag, None).await;
                                }
                                let this_chunk = if defer {
                                    chunk_slot.clone().expect("chunk is kept while deferring")
                                } else {
                                    chunk_slot.take().expect("chunk is taken once")
                                };
                                let epoch = crate::notifications::outcome_ready::foreground_epoch();
                                // Time spent waiting for the app is not time spent transcribing
                                started = Instant::now();
                                let outcome = transcribe_chunk_with_provider(
                                    &engine_clone,
                                    this_chunk,
                                    &app_clone,
                                    prompt_snapshot.clone(),
                                    abort_flag.clone(),
                                    defer && !deferred_once,
                                )
                                .await;
                                // The flag comes from the webview and can lag behind the real
                                // state. A refusal means we were in the background: wait for the
                                // next time the app comes to the front, once. A second refusal is
                                // a real failure and is reported by the call itself.
                                if defer
                                    && !deferred_once
                                    && !abort_flag.load(Ordering::SeqCst)
                                    && matches!(&outcome, Err(TranscriptionError::EngineFailed(m)) if is_gpu_refusal(m))
                                {
                                    deferred_once = true;
                                    // The app may already be back in front: the refusal can come from the
                                    // stretch in the background that ended while the chunk was running.
                                    // Then retry now. Otherwise wait for the next return to the front,
                                    // but not forever: a stale flag must not stall every chunk behind it.
                                    if crate::notifications::outcome_ready::foreground_epoch() <= epoch {
                                        crate::notifications::outcome_ready::set_foreground(false);
                                        let _ = tokio::time::timeout(
                                            std::time::Duration::from_secs(120),
                                            wait_for_foreground(&abort_flag, Some(epoch)),
                                        )
                                        .await;
                                    }
                                    continue;
                                }
                                break outcome;
                            };
                            let took_ms = started.elapsed().as_millis() as u64;

                            if abort_flag.load(Ordering::SeqCst) {
                                // Cut short by "skip": empty text means it never finished, and
                                // says nothing about how fast this machine is.
                                if matches!(&outcome, Ok((text, _, _)) if text.is_empty()) {
                                    CHUNKS_SKIPPED.fetch_add(batch_size, Ordering::SeqCst);
                                }
                            } else {
                                processing_ms_total += took_ms;
                                calls_timed += 1;
                            }

                            match outcome {
                                Ok((transcript, line_confidence, is_partial)) => {
                                    let confidence_str = match &line_confidence {
                                        Some(c) => format!("{:.2}", c.confidence),
                                        None => "N/A".to_string(),
                                    };

                                    info!("🔍 Worker {} transcription result: text='{}', confidence={}, partial={}",
                worker_id, transcript, confidence_str, is_partial);

                                    if should_emit_transcript(&transcript) {
                                        // PERFORMANCE: Only log transcription results, not every processing step
                                        info!("✅ Worker {} transcribed: {} (confidence: {}, partial: {})",
                                              worker_id, transcript, confidence_str, is_partial);

                                        // Emit speech-detected event for frontend UX (only on first detection per session)
                                        // This is lightweight and provides better user feedback
                                        let current_flag = SPEECH_DETECTED_EMITTED.load(Ordering::SeqCst);
                                        info!("🔍 Checking speech-detected flag: current={}, will_emit={}", current_flag, !current_flag);

                                        if !current_flag {
                                            SPEECH_DETECTED_EMITTED.store(true, Ordering::SeqCst);
                                            match app_clone.emit("speech-detected", serde_json::json!({
                                                "message": "Speech activity detected"
                                            })) {
                                                Ok(_) => info!("🎤 ✅ First speech detected - successfully emitted speech-detected event"),
                                                Err(e) => error!("🎤 ❌ Failed to emit speech-detected event: {}", e),
                                            }
                                        } else {
                                            info!("🔍 Speech already detected in this session, not re-emitting");
                                        }

                                        // Generate sequence ID and calculate timestamps FIRST
                                        let sequence_id = SEQUENCE_COUNTER.fetch_add(1, Ordering::SeqCst);
                                        let audio_start_time = chunk_timestamp; // Already in seconds from recording start
                                        let audio_end_time = chunk_timestamp + chunk_duration;

                                        // Save structured transcript segment to recording manager (only final results)
                                        // Save ALL segments (partial and final) to ensure complete JSON
                                        // Create structured segment with full timestamp data
                                        // NOTE: This is now handled via the transcript-update event emission below
                                        // The recording_commands module listens to these events and saves them
                                        // This decouples the transcription worker from direct RECORDING_MANAGER access

                                        // Emit transcript update with NEW recording-relative timestamps

                                        // What the engine knew about this line, for the save at Stop.
                                        if let Some(known) = &line_confidence {
                                            confidence::live_record(audio_start_time, known);
                                        }
                                        let uncertain = line_confidence.as_ref().and_then(|c| c.uncertain.as_ref());

                                        let update = TranscriptUpdate {
                                            text: transcript,
                                            timestamp: format_current_timestamp(), // Wall-clock for reference
                                            source: "Audio".to_string(),
                                            sequence_id,
                                            chunk_start_time: chunk_timestamp, // Legacy compatibility
                                            is_partial,
                                            // Real model output or nothing: no default is invented
                                            confidence: line_confidence.as_ref().map(|c| c.confidence),
                                            uncertain_word: uncertain.map(|w| w.text.clone()),
                                            uncertain_start: uncertain.map(|w| w.start as u32),
                                            uncertain_end: uncertain.map(|w| w.end as u32),
                                            // NEW: Recording-relative timestamps for sync
                                            audio_start_time,
                                            audio_end_time,
                                            duration: chunk_duration,
                                        };

                                        if let Err(e) = app_clone.emit("transcript-update", &update)
                                        {
                                            error!(
                                                "Worker {}: Failed to emit transcript update: {}",
                                                worker_id, e
                                            );
                                        }
                                        // PERFORMANCE: Removed verbose logging of every emission
                                    }
                                }
                                Err(e) => {
                                    // Improved error handling with specific cases
                                    match e {
                                        TranscriptionError::AudioTooShort { .. } => {
                                            // Skip silently, this is expected for very short chunks
                                            info!("Worker {}: {}", worker_id, e);
                                            chunks_completed_clone.fetch_add(batch_size, Ordering::SeqCst);
                                            continue;
                                        }
                                        TranscriptionError::ModelNotLoaded => {
                                            warn!("Worker {}: Model unloaded during transcription", worker_id);
                                            chunks_completed_clone.fetch_add(batch_size, Ordering::SeqCst);
                                            continue;
                                        }
                                        _ => {
                                            warn!("Worker {}: Transcription failed: {}", worker_id, e);
                                            let _ = app_clone.emit("transcription-warning", e.to_string());
                                        }
                                    }
                                }
                            }

                            // Mark the chunks as completed
                            let completed =
                                chunks_completed_clone.fetch_add(batch_size, Ordering::SeqCst) + batch_size;
                            let queued = chunks_queued_clone.load(Ordering::SeqCst);

                            // PERFORMANCE: Only log progress every 5th chunk to reduce I/O overhead,
                            // but every call while draining: they are far apart and someone is waiting.
                            if completed / 5 != (completed - batch_size) / 5
                                || should_log_this_chunk
                                || input_finished_clone.load(Ordering::SeqCst)
                            {
                                info!(
                                    "Worker {}: Progress {}/{} chunks ({:.1}%)",
                                    worker_id,
                                    completed,
                                    queued,
                                    (completed as f64 / queued.max(1) as f64 * 100.0)
                                );
                            }

                            // What is left, as whisper calls: merged chunks share one, so this is
                            // fewer than the chunks left. Take in whatever arrived meanwhile first.
                            {
                                let mut receiver = work_receiver_clone.lock().await;
                                while let Ok(chunk) = receiver.try_recv() {
                                    pending.push_back(chunk);
                                }
                            }
                            let calls_left = if merge_enabled {
                                merged_call_count(&spans_of(&pending))
                            } else {
                                pending.len()
                            };
                            let chunks_left = queued.saturating_sub(completed);
                            let ms_per_call = (calls_timed > 0).then(|| processing_ms_total / calls_timed);
                            // The frontend multiplies `avg_chunk_ms` by the chunks it has left, so with
                            // chunks sharing calls it is what one queued chunk costs, not one call.
                            let avg_chunk_ms = ms_per_call.map(|ms| {
                                if chunks_left == 0 {
                                    ms
                                } else {
                                    ((ms as f64 * calls_left.max(1) as f64 / chunks_left as f64).round() as u64).max(1)
                                }
                            });

                            // Emit progress event for frontend
                            emit_transcription_progress(&app_clone, worker_id, completed, queued, avg_chunk_ms);

                            // Still recording, but the queue would take a long time to clear: tell the
                            // user now rather than when Stop hangs.
                            if !input_finished_clone.load(Ordering::SeqCst) {
                                if let Some(ms_per_call) = ms_per_call {
                                    let est_seconds = calls_left as f64 * ms_per_call as f64 / 1000.0;
                                    if chunks_left >= 2
                                        && est_seconds > FALLING_BEHIND_SECS
                                        && !FALLING_BEHIND_WARNED.swap(true, Ordering::SeqCst)
                                    {
                                        warn!(
                                            "🐢 Transcription is falling behind: {} chunk(s) queued, ~{:.0}s to clear ({} '{}')",
                                            chunks_left, est_seconds, engine_name, current_model
                                        );
                                        let _ = app_clone.emit("transcription-falling-behind", serde_json::json!({
                                            "provider": engine_name,
                                            "model": current_model,
                                            "backlog": chunks_left,
                                            "est_seconds": est_seconds.round() as u64,
                                            // Parakeet stays fast on CPU-only machines, Whisper large models do not
                                            "suggest_provider": matches!(engine_clone, TranscriptionEngine::Whisper(_))
                                                .then_some("parakeet"),
                                        }));
                                    }
                                }
                            }
                        }
                        None => {
                            // No more chunks available
                            if input_finished_clone.load(Ordering::SeqCst) {
                                // Double-check that all queued chunks are actually completed
                                let final_queued = chunks_queued_clone.load(Ordering::SeqCst);
                                let final_completed = chunks_completed_clone.load(Ordering::SeqCst);

                                if final_completed >= final_queued {
                                    info!(
                                        "👷 Worker {} finishing - all {}/{} chunks processed",
                                        worker_id, final_completed, final_queued
                                    );
                                    break;
                                } else {
                                    warn!("👷 Worker {} detected potential chunk loss: {}/{} completed, waiting...", worker_id, final_completed, final_queued);
                                    // AGGRESSIVE POLLING: Reduced from 50ms to 5ms for faster chunk detection during shutdown
                                    tokio::time::sleep(tokio::time::Duration::from_millis(5)).await;
                                }
                            } else {
                                // AGGRESSIVE POLLING: Reduced from 10ms to 1ms for faster response during shutdown
                                tokio::time::sleep(tokio::time::Duration::from_millis(1)).await;
                            }
                        }
                    }
                }

                info!("👷 Worker {} completed", worker_id);
            });

            worker_handles.push(worker_handle);
        }

        // Main dispatcher: receive chunks and distribute to workers
        let mut receiver = transcription_receiver;
        while let Some(chunk) = receiver.recv().await {
            #[cfg(target_os = "ios")]
            if backlog_is_full(
                chunks_queued.load(Ordering::SeqCst),
                chunks_completed.load(Ordering::SeqCst),
                MAX_PENDING_CHUNKS,
            ) {
                let left_out = CHUNKS_DEFERRED.fetch_add(1, Ordering::SeqCst) + 1;
                if left_out == 1 || left_out % 20 == 0 {
                    warn!(
                        "⏸️ {} chunk(s) not queued: {} are already waiting (the app is in the background). The audio is kept; \"Transcribe the rest\" will fill the gap.",
                        left_out, MAX_PENDING_CHUNKS
                    );
                }
                continue;
            }
            let queued = chunks_queued.fetch_add(1, Ordering::SeqCst) + 1;
            info!(
                "📥 Dispatching chunk {} to workers (total queued: {})",
                chunk.chunk_id, queued
            );

            if let Err(_) = work_sender.send(chunk) {
                error!("❌ Failed to send chunk to workers - this should not happen!");
                break;
            }
        }

        // Signal that input is finished
        input_finished.store(true, Ordering::SeqCst);
        DRAIN_STARTED.store(true, Ordering::SeqCst);
        drop(work_sender); // Close the channel to signal workers

        let total_chunks_queued = chunks_queued.load(Ordering::SeqCst);
        info!("📭 Input finished with {} total chunks queued. Waiting for all {} workers to complete...",
              total_chunks_queued, NUM_WORKERS);

        // Emit final chunk count to frontend
        let _ = app.emit("transcription-queue-complete", serde_json::json!({
            "total_chunks": total_chunks_queued,
            "message": format!("{} chunks queued for processing - waiting for completion", total_chunks_queued)
        }));

        // Wait for all workers to complete
        for (worker_id, handle) in worker_handles.into_iter().enumerate() {
            if let Err(e) = handle.await {
                error!("❌ Worker {} panicked: {:?}", worker_id, e);
            } else {
                info!("✅ Worker {} completed successfully", worker_id);
            }
        }

        // Final verification with retry logic to catch any stragglers
        let mut verification_attempts = 0;
        const MAX_VERIFICATION_ATTEMPTS: u32 = 10;

        loop {
            let final_queued = chunks_queued.load(Ordering::SeqCst);
            let final_completed = chunks_completed.load(Ordering::SeqCst);

            if final_queued == final_completed {
                info!(
                    "🎉 ALL {} chunks processed successfully - ZERO chunks lost!",
                    final_completed
                );
                break;
            } else if verification_attempts < MAX_VERIFICATION_ATTEMPTS {
                verification_attempts += 1;
                warn!("⚠️ Chunk count mismatch (attempt {}): {} queued, {} completed - waiting for stragglers...",
                     verification_attempts, final_queued, final_completed);

                // Wait a bit for any remaining chunks to be processed
                tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
            } else {
                error!(
                    "❌ CRITICAL: After {} attempts, chunk loss detected: {} queued, {} completed",
                    MAX_VERIFICATION_ATTEMPTS, final_queued, final_completed
                );

                crate::record_flow::failure::record_chunk_loss((final_queued - final_completed) as u64);

                // Emit critical error event
                let _ = app.emit(
                    "transcript-chunk-loss-detected",
                    serde_json::json!({
                        "chunks_queued": final_queued,
                        "chunks_completed": final_completed,
                        "chunks_lost": final_queued - final_completed,
                        "message": "Some transcript chunks may have been lost during shutdown"
                    }),
                );
                break;
            }
        }

        info!("✅ Parallel transcription task completed - all workers finished, ready for model unload");
    })
}

// ---- Backgrounded on iOS: wait for the app to come back instead of failing ----
//
// iOS refuses GPU work from a backgrounded app. ggml's Metal command buffer fails with
// `BackgroundExecutionNotPermitted` and whisper reports error -6 (failed to encode). Recording
// goes on in the background (audio background mode) and its audio is saved, so a Whisper chunk
// that meets this waits in the queue and is transcribed once the app is in front again.

/// Whisper on the GPU is the only engine that stops in the background.
use crate::foreground::{is_gpu_refusal, wait_for_foreground};

fn defers_in_background(engine: &TranscriptionEngine) -> bool {
    cfg!(target_os = "ios")
        && matches!(engine, TranscriptionEngine::Whisper(_))
        && crate::whisper_engine::whisper_gpu_usable()
}

/// Transcribe audio chunk using the appropriate provider (Whisper, Parakeet, or trait-based)
/// Returns: (text, line confidence Option, is_partial)
async fn transcribe_chunk_with_provider<R: Runtime>(
    engine: &TranscriptionEngine,
    chunk: AudioChunk,
    app: &AppHandle<R>,
    initial_prompt: Option<String>,
    abort: Arc<AtomicBool>,
    quiet_on_gpu_refusal: bool,
) -> std::result::Result<(String, Option<LineConfidence>, bool), TranscriptionError> {
    // Convert to 16kHz mono for transcription
    let transcription_data = if chunk.sample_rate != 16000 {
        crate::audio::audio_processing::resample_audio(&chunk.data, chunk.sample_rate, 16000)
    } else {
        chunk.data
    };

    // Skip VAD processing here since the pipeline already extracted speech using VAD
    let speech_samples = transcription_data;

    // Check for empty samples - improved error handling
    if speech_samples.is_empty() {
        warn!(
            "Audio chunk {} is empty, skipping transcription",
            chunk.chunk_id
        );
        return Err(TranscriptionError::AudioTooShort {
            samples: 0,
            minimum: 1600, // 100ms at 16kHz
        });
    }

    // Calculate energy for logging/monitoring only
    let energy: f32 =
        speech_samples.iter().map(|&x| x * x).sum::<f32>() / speech_samples.len() as f32;
    info!(
        "Processing speech audio chunk {} with {} samples (energy: {:.6})",
        chunk.chunk_id,
        speech_samples.len(),
        energy
    );

    // Transcribe using the appropriate engine (with improved error handling)
    match engine {
        TranscriptionEngine::Whisper(whisper_engine) => {
            // Get language preference from global state
            let language = crate::recording_health::recording_language();

            match whisper_engine
                .transcribe_audio_scored_abortable(
                    speech_samples,
                    language,
                    initial_prompt,
                    Some(abort),
                )
                .await
            {
                Ok(scored) => {
                    let cleaned_text = scored.text.trim().to_string();
                    if cleaned_text.is_empty() {
                        return Ok((String::new(), scored.confidence, scored.is_partial));
                    }

                    info!(
                        "Whisper transcription complete for chunk {}: '{}' (confidence: {}, partial: {})",
                        chunk.chunk_id,
                        cleaned_text,
                        scored.confidence.as_ref().map_or("N/A".to_string(), |c| format!("{:.2}", c.confidence)),
                        scored.is_partial
                    );

                    if let Some(code) = scored.language.as_deref() {
                        crate::recording_health::note_heard_language(code);
                    }

                    Ok((cleaned_text, scored.confidence, scored.is_partial))
                }
                Err(e) => {
                    error!(
                        "Whisper transcription failed for chunk {}: {}",
                        chunk.chunk_id, e
                    );

                    let transcription_error = TranscriptionError::EngineFailed(e.to_string());
                    if quiet_on_gpu_refusal && is_gpu_refusal(&e.to_string()) {
                        // The caller waits for the app to come back and tries again.
                        warn!("Chunk {} waits: the GPU is not available in the background", chunk.chunk_id);
                        return Err(transcription_error);
                    }
                    crate::record_flow::failure::record_engine_failed(&e.to_string());
                    let _ = app.emit(
                        "transcription-error",
                        &serde_json::json!({
                            "error": transcription_error.to_string(),
                            "userMessage": format!("Transcription failed: {}", transcription_error),
                            "actionable": false,
                            "phase": "active"
                        }),
                    );

                    Err(transcription_error)
                }
            }
        }
        TranscriptionEngine::Parakeet(parakeet_engine) => {
            if initial_prompt.as_ref().is_some_and(|p| !p.is_empty()) {
                PARAKEET_PROMPT_UNSUPPORTED_WARNED.call_once(|| {
                    warn!(
                        "Parakeet transcription engine has no initial_prompt/hotword support - \
                         shared dictionary vocabulary will not influence Parakeet transcriptions"
                    );
                });
            }

            match parakeet_engine.transcribe_audio_scored(speech_samples).await {
                Ok((text, confidence)) => {
                    let cleaned_text = text.trim().to_string();
                    if cleaned_text.is_empty() {
                        return Ok((String::new(), None, false));
                    }

                    info!(
                        "Parakeet transcription complete for chunk {}: '{}'",
                        chunk.chunk_id, cleaned_text
                    );

                    // Parakeet gives no partial results
                    Ok((cleaned_text, confidence, false))
                }
                Err(e) => {
                    error!(
                        "Parakeet transcription failed for chunk {}: {}",
                        chunk.chunk_id, e
                    );

                    let transcription_error = TranscriptionError::EngineFailed(e.to_string());
                    crate::record_flow::failure::record_engine_failed(&e.to_string());
                    let _ = app.emit(
                        "transcription-error",
                        &serde_json::json!({
                            "error": transcription_error.to_string(),
                            "userMessage": format!("Transcription failed: {}", transcription_error),
                            "actionable": false,
                            "phase": "active"
                        }),
                    );

                    Err(transcription_error)
                }
            }
        }
        TranscriptionEngine::Provider(provider) => {
            // NEW: Trait-based provider (clean, unified interface)
            let language = crate::recording_health::recording_language();

            match provider.transcribe(speech_samples, language).await {
                Ok(result) => {
                    let cleaned_text = result.text.trim().to_string();
                    if cleaned_text.is_empty() {
                        return Ok((String::new(), result.line_confidence, result.is_partial));
                    }

                    // hviske reads Danish only, whatever the language setting says.
                    if provider.provider_name() == "hviske" {
                        crate::recording_health::note_heard_language("da");
                    }

                    let confidence_str = match result.confidence {
                        Some(c) => format!("confidence: {:.2}", c),
                        None => "no confidence".to_string(),
                    };

                    info!(
                        "{} transcription complete for chunk {}: '{}' ({}, partial: {})",
                        provider.provider_name(),
                        chunk.chunk_id,
                        cleaned_text,
                        confidence_str,
                        result.is_partial
                    );

                    Ok((cleaned_text, result.line_confidence, result.is_partial))
                }
                Err(e) => {
                    error!(
                        "{} transcription failed for chunk {}: {}",
                        provider.provider_name(),
                        chunk.chunk_id,
                        e
                    );

                    crate::record_flow::failure::record_engine_failed(&e.to_string());
                    let _ = app.emit(
                        "transcription-error",
                        &serde_json::json!({
                            "error": e.to_string(),
                            "userMessage": format!("Transcription failed: {}", e),
                            "actionable": false,
                            "phase": "active"
                        }),
                    );

                    Err(e)
                }
            }
        }
    }
}

/// Format current timestamp (wall-clock time)
fn format_current_timestamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();

    let hours = (now.as_secs() / 3600) % 24;
    let minutes = (now.as_secs() / 60) % 60;
    let seconds = now.as_secs() % 60;

    format!("{:02}:{:02}:{:02}", hours, minutes, seconds)
}

/// Format recording-relative time as [MM:SS]
#[allow(dead_code)]
fn format_recording_time(seconds: f64) -> String {
    let total_seconds = seconds.floor() as u64;
    let minutes = total_seconds / 60;
    let secs = total_seconds % 60;

    format!("[{:02}:{:02}]", minutes, secs)
    }

    #[cfg(test)]
    mod tests {
    #[test]
    fn a_backlog_at_the_limit_is_full() {
        use super::backlog_is_full as full;
        assert!(!full(0, 0, 30));
        assert!(!full(35, 6, 30)); // 29 waiting
        assert!(full(36, 6, 30)); // 30 waiting
        assert!(full(10, 11, 1) == false, "completed past queued saturates to zero");
    }

        use super::*;

        #[test]
        fn keeps_short_acknowledgements() {
            assert!(should_emit_transcript("Yes"));
            assert!(should_emit_transcript("ok"));
        }

        #[test]
        fn drops_empty_and_whitespace_only() {
            assert!(!should_emit_transcript(""));
            assert!(!should_emit_transcript("   "));
        }

        fn span(start: f64, secs: f64) -> Span {
            Span { start, secs, sample_rate: 48_000 }
        }

        #[test]
        fn short_segments_waiting_in_the_queue_share_one_call() {
            // The 20 s test recording: four short segments queued behind the one being transcribed
            let queued = [span(5.0, 1.1), span(7.0, 1.8), span(9.5, 1.8), span(11.5, 8.2)];
            assert_eq!(merge_len(&queued), 4);
            assert_eq!(merged_call_count(&queued), 1);
        }

        #[test]
        fn a_call_never_holds_more_than_one_whisper_window() {
            let queued = [span(0.0, 12.0), span(12.5, 12.0), span(25.0, 12.0)];
            // 12 + 0.3 + 12 fits, another 12 does not
            assert_eq!(merge_len(&queued), 2);
            assert_eq!(merged_call_count(&queued), 2);
        }

        #[test]
        fn a_long_pause_starts_a_new_row() {
            let queued = [span(0.0, 2.0), span(10.0, 2.0)];
            assert_eq!(merge_len(&queued), 1);
            assert_eq!(merged_call_count(&queued), 2);
        }

        #[test]
        fn a_segment_longer_than_the_window_goes_alone() {
            let queued = [span(0.0, 40.0), span(41.0, 1.0)];
            assert_eq!(merge_len(&queued), 1);
        }

        #[test]
        fn different_sample_rates_are_never_mixed() {
            let queued = [span(0.0, 1.0), Span { start: 1.5, secs: 1.0, sample_rate: 16_000 }];
            assert_eq!(merge_len(&queued), 1);
        }

        #[test]
        fn an_empty_queue_needs_no_calls() {
            assert_eq!(merge_len(&[]), 0);
            assert_eq!(merged_call_count(&[]), 0);
        }

        #[test]
        fn merged_chunk_keeps_the_first_timestamp_and_separates_segments_with_silence() {
            use crate::audio::recording_state::DeviceType;
            let chunk = |id: u64, timestamp: f64, samples: usize| AudioChunk {
                data: vec![0.5; samples],
                sample_rate: 16_000,
                timestamp,
                chunk_id: id,
                device_type: DeviceType::Microphone,
            };
            let merged = merge_chunks(vec![chunk(3, 5.0, 16_000), chunk(4, 7.0, 8_000)]).unwrap();
            assert_eq!(merged.chunk_id, 3);
            assert_eq!(merged.timestamp, 5.0);
            // 1 s + 0.3 s of silence + 0.5 s
            assert_eq!(merged.data.len(), 16_000 + 4_800 + 8_000);
            assert!(merged.data[16_000..20_800].iter().all(|&s| s == 0.0));
            assert!(merge_chunks(vec![]).is_none());
            assert_eq!(merge_chunks(vec![chunk(9, 1.0, 100)]).unwrap().data.len(), 100);
        }

        #[test]
        fn skip_is_refused_while_recording_and_counts_the_backlog_after_stop() {
            // Statics are shared, and this is the only test that touches them.
            DRAIN_STARTED.store(false, Ordering::SeqCst);
            TRANSCRIPTION_SKIP.store(false, Ordering::SeqCst);
            assert!(skip_pending_transcription().is_err());
            assert!(!TRANSCRIPTION_SKIP.load(Ordering::SeqCst), "a refused skip must not drop the live transcript");

            CHUNKS_QUEUED.store(5, Ordering::SeqCst);
            CHUNKS_COMPLETED.store(2, Ordering::SeqCst);
            DRAIN_STARTED.store(true, Ordering::SeqCst);
            assert_eq!(skip_pending_transcription(), Ok(3));
            assert!(TRANSCRIPTION_SKIP.load(Ordering::SeqCst));

            TRANSCRIPTION_SKIP.store(false, Ordering::SeqCst);
            DRAIN_STARTED.store(false, Ordering::SeqCst);
        }
    }
