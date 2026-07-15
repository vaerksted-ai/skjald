use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use log::{info, warn};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::audio::stream::AudioStream;
use crate::audio::transcription::{
    get_or_init_transcription_engine, validate_transcription_model_ready, TranscriptionEngine,
};
use crate::audio::vad::{ContinuousVadProcessor, SpeechSegment};
use crate::audio::{default_input_device, AudioChunk, RecordingDeviceType, RecordingState};
use crate::dictionary;
use crate::state::AppState;

/// Redemption time (ms) the VAD uses to bridge natural pauses within an utterance -
/// same value the old one-shot-at-release implementation used.
const VAD_REDEMPTION_MS: u32 = 1000;

/// Audio capture always resamples to this rate at the source (see
/// `AudioCapture::process_audio_data`'s `TARGET_SAMPLE_RATE`), so it's safe to construct the
/// VAD processor with this fixed rate up front rather than waiting for the first chunk to
/// arrive to discover it.
const DICTATION_SAMPLE_RATE: u32 = 48000;

/// How often the periodic chunk task pulls newly-arrived audio through VAD and
/// transcribes whatever speech falls out, while the hotkey is still held.
const CHUNK_INTERVAL: Duration = Duration::from_secs(3);

/// Minimum time between `dictation-audio-level` emissions, so the HUD's waveform gets a
/// steady ~10fps of updates instead of one event per (much more frequent) audio callback.
const AUDIO_LEVEL_EMIT_INTERVAL: Duration = Duration::from_millis(100);

/// Payload for the `dictation-audio-level` event, consumed by the HUD's live waveform
/// (`frontend/src/app/dictation-hud/page.tsx`) while the session is listening.
#[derive(Debug, Serialize, Clone)]
struct DictationAudioLevel {
    rms: f32,
    peak: f32,
}

/// RMS and peak absolute amplitude of a chunk of f32 mic samples, each in `[0.0, 1.0]`
/// (assuming well-formed, normalized input samples in `[-1.0, 1.0]`).
fn compute_audio_level(samples: &[f32]) -> DictationAudioLevel {
    let mut sum_sq = 0.0f32;
    let mut peak = 0.0f32;
    for &sample in samples {
        sum_sq += sample * sample;
        let abs = sample.abs();
        if abs > peak {
            peak = abs;
        }
    }
    let rms = (sum_sq / samples.len() as f32).sqrt();
    DictationAudioLevel { rms, peak }
}

/// A single push-to-talk dictation capture, from hotkey-down to hotkey-up.
///
/// Owns a dedicated `RecordingState` (never the shared meeting-recording one) and a
/// mic-only `AudioStream`. Raw samples are still buffered as they arrive (the drain
/// task below), but a second periodic task now feeds the unprocessed tail of that
/// buffer through a streaming `ContinuousVadProcessor` every few seconds and
/// transcribes each resulting speech segment as it completes - mirroring how
/// `audio::pipeline::AudioPipeline` drives VAD incrementally during meeting
/// recording. `stop()` only has to handle the last (small) trailing remainder,
/// instead of running VAD + transcription over the whole utterance in one pass.
pub struct DictationSession {
    state: Arc<RecordingState>,
    stream: AudioStream,
    buffer: Arc<std::sync::Mutex<Vec<f32>>>,
    drain_handle: tokio::task::JoinHandle<()>,

    /// Incremental VAD state. Shared with the periodic chunk task and reused one
    /// final time in `stop()` to process the trailing tail + flush.
    vad: Arc<std::sync::Mutex<ContinuousVadProcessor>>,
    /// Count of samples in `buffer` already handed to `vad` - everything beyond this
    /// index is the "unprocessed tail" the next tick (or `stop()`) needs to pick up.
    processed_offset: Arc<std::sync::Mutex<usize>>,
    /// Transcribed text of each completed chunk, in order. Joined together in `stop()`.
    partial_texts: Arc<std::sync::Mutex<Vec<String>>>,

    /// Runs every `CHUNK_INTERVAL` while the key is held: drains the unprocessed
    /// tail of `buffer` through `vad` and transcribes any resulting speech.
    chunk_handle: tokio::task::JoinHandle<()>,
    /// Tells the chunk task to stop after it finishes whatever it's currently doing
    /// (rather than `abort()`-ing it mid-transcription, which could silently drop the
    /// text of a chunk that was already pulled out of the VAD but not yet transcribed).
    chunk_stop_tx: oneshot::Sender<()>,

    model_ready: Arc<ModelReadyGate>,
    /// Shared dictionary vocabulary hint, built at most once (lazily, on first use)
    /// rather than re-queried for every chunk.
    initial_prompt: Arc<tokio::sync::OnceCell<Option<String>>>,
    started_at: Instant,
}

impl DictationSession {
    pub async fn start<R: Runtime>(app: &AppHandle<R>) -> Result<Self> {
        let started_at = Instant::now();
        let mic_device = Arc::new(default_input_device()?);
        info!("Dictation: starting session on microphone '{}'", mic_device.name);

        // Dictation bypasses the meeting-recording flow entirely, which is where the
        // configured transcription model (Whisper or Parakeet, per the user's Transcription
        // settings) normally gets lazily loaded on first use. Kick that same provider-aware
        // validation off here in the background, in parallel with mic capture, so the model
        // is (usually already) ready by the time the first chunk needs transcribing.
        let app_handle = app.clone();
        let model_ready_handle =
            tokio::spawn(async move { validate_transcription_model_ready(&app_handle).await });
        let model_ready = Arc::new(ModelReadyGate::new(model_ready_handle));

        let state = RecordingState::new();
        state.start_recording()?;

        let (tx, mut rx) = mpsc::unbounded_channel::<AudioChunk>();
        state.set_audio_sender(tx);

        let stream = AudioStream::create(
            mic_device.clone(),
            state.clone(),
            RecordingDeviceType::Microphone,
            None,
        )
        .await?;
        state.set_microphone_device(mic_device);

        let buffer = Arc::new(std::sync::Mutex::new(Vec::new()));

        let buffer_clone = buffer.clone();
        let app_for_levels = app.clone();
        let drain_handle = tokio::spawn(async move {
            // Far enough in the past that the very first chunk always emits immediately.
            let mut last_level_emit = Instant::now()
                .checked_sub(AUDIO_LEVEL_EMIT_INTERVAL)
                .unwrap_or_else(Instant::now);
            while let Some(chunk) = rx.recv().await {
                if !chunk.data.is_empty() && last_level_emit.elapsed() >= AUDIO_LEVEL_EMIT_INTERVAL {
                    let level = compute_audio_level(&chunk.data);
                    let _ = app_for_levels.emit("dictation-audio-level", level);
                    last_level_emit = Instant::now();
                }

                if let Ok(mut buf) = buffer_clone.lock() {
                    buf.extend_from_slice(&chunk.data);
                }
            }
        });

        let vad = Arc::new(std::sync::Mutex::new(ContinuousVadProcessor::new(
            DICTATION_SAMPLE_RATE,
            VAD_REDEMPTION_MS,
        )?));
        let processed_offset = Arc::new(std::sync::Mutex::new(0usize));
        let partial_texts: Arc<std::sync::Mutex<Vec<String>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let initial_prompt: Arc<tokio::sync::OnceCell<Option<String>>> =
            Arc::new(tokio::sync::OnceCell::new());

        let (chunk_stop_tx, mut chunk_stop_rx) = oneshot::channel::<()>();

        let chunk_handle = {
            let app = app.clone();
            let vad = vad.clone();
            let buffer = buffer.clone();
            let processed_offset = processed_offset.clone();
            let partial_texts = partial_texts.clone();
            let model_ready = model_ready.clone();
            let initial_prompt = initial_prompt.clone();
            tokio::spawn(async move {
                let mut ticker = tokio::time::interval(CHUNK_INTERVAL);
                // tokio::time::interval fires its first tick immediately - consume it so the
                // real cadence starts at ~CHUNK_INTERVAL rather than t=0.
                ticker.tick().await;
                loop {
                    tokio::select! {
                        _ = ticker.tick() => {
                            if let Err(e) = process_pending_chunk(
                                &app,
                                &vad,
                                &buffer,
                                &processed_offset,
                                &partial_texts,
                                &model_ready,
                                &initial_prompt,
                            )
                            .await
                            {
                                warn!("Dictation: periodic chunk processing failed: {}", e);
                            }
                        }
                        _ = &mut chunk_stop_rx => {
                            break;
                        }
                    }
                }
            })
        };

        Ok(Self {
            state,
            stream,
            buffer,
            drain_handle,
            vad,
            processed_offset,
            partial_texts,
            chunk_handle,
            chunk_stop_tx,
            model_ready,
            initial_prompt,
            started_at,
        })
    }

    /// Milliseconds elapsed since this session was started (hotkey-down), for persisting
    /// alongside the transcribed text once the session finishes.
    pub fn elapsed_ms(&self) -> u128 {
        self.started_at.elapsed().as_millis()
    }

    /// Stop capture, flush any trailing speech through VAD, and join all the chunk
    /// transcriptions gathered during the hold. Returns an empty string if nothing
    /// was said.
    pub async fn stop<R: Runtime>(self, app: &AppHandle<R>) -> Result<String> {
        if let Err(e) = self.stream.stop() {
            warn!("Dictation: error stopping audio stream: {}", e);
        }
        // Dropping the only sender clone (via stop_recording) lets the drain task's
        // rx.recv() return None and exit on its own once queued chunks are flushed.
        self.state.stop_recording();
        let _ = self.drain_handle.await;
        self.state.cleanup();

        // Ask the periodic chunk task to stop after it finishes whatever it's doing
        // right now (a tick already in flight keeps running to completion so its
        // segments' text isn't lost), then wait for it to actually exit before we
        // touch the shared VAD/buffer state ourselves.
        let _ = self.chunk_stop_tx.send(());
        let _ = self.chunk_handle.await;

        // Process whatever raw audio arrived after the chunk task's last tick, plus
        // flush the VAD processor for any trailing speech it hadn't yet closed out.
        let tail: Vec<f32> = {
            let offset = *self
                .processed_offset
                .lock()
                .map_err(|_| anyhow!("dictation processed_offset poisoned"))?;
            let buf = self
                .buffer
                .lock()
                .map_err(|_| anyhow!("dictation buffer poisoned"))?;
            if offset < buf.len() {
                buf[offset..].to_vec()
            } else {
                Vec::new()
            }
        };

        let final_segments = {
            let mut vad = self
                .vad
                .lock()
                .map_err(|_| anyhow!("dictation vad poisoned"))?;
            let mut segments = if tail.is_empty() {
                Vec::new()
            } else {
                vad.process_audio(&tail)?
            };
            segments.extend(vad.flush()?);
            segments
        };

        if !final_segments.is_empty() {
            info!(
                "Dictation: stop() transcribing {} trailing speech segment(s)",
                final_segments.len()
            );
            transcribe_segments_and_accumulate(
                app,
                final_segments,
                &self.partial_texts,
                &self.model_ready,
                &self.initial_prompt,
            )
            .await?;
        }

        let joined = self
            .partial_texts
            .lock()
            .map_err(|_| anyhow!("dictation partial_texts poisoned"))?
            .join(" ");
        let trimmed = joined.trim().to_string();

        if trimmed.is_empty() {
            info!("Dictation: no speech detected");
        }

        Ok(trimmed)
    }
}

/// Caches the one-time model-readiness check so it's actually awaited exactly once,
/// no matter which caller - the periodic chunk task's first tick, or `stop()`'s
/// trailing flush if the hotkey was released before any tick fired - gets there first.
struct ModelReadyGate {
    handle: std::sync::Mutex<Option<JoinHandle<Result<(), String>>>>,
    result: tokio::sync::OnceCell<Result<(), String>>,
}

impl ModelReadyGate {
    fn new(handle: JoinHandle<Result<(), String>>) -> Self {
        Self {
            handle: std::sync::Mutex::new(Some(handle)),
            result: tokio::sync::OnceCell::new(),
        }
    }

    async fn ensure_ready(&self) -> Result<(), String> {
        self.result
            .get_or_init(|| async {
                let handle = self
                    .handle
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
                match handle {
                    Some(h) => h
                        .await
                        .map_err(|e| format!("model readiness check panicked: {}", e))
                        .and_then(|r| r),
                    // Should not happen: OnceCell::get_or_init only ever runs this closure once.
                    None => Ok(()),
                }
            })
            .await
            .clone()
    }
}

/// Pull whatever raw samples have arrived since the last tick, run them through VAD,
/// and transcribe + accumulate any resulting speech segments.
async fn process_pending_chunk<R: Runtime>(
    app: &AppHandle<R>,
    vad: &std::sync::Mutex<ContinuousVadProcessor>,
    buffer: &std::sync::Mutex<Vec<f32>>,
    processed_offset: &std::sync::Mutex<usize>,
    partial_texts: &std::sync::Mutex<Vec<String>>,
    model_ready: &ModelReadyGate,
    initial_prompt: &tokio::sync::OnceCell<Option<String>>,
) -> Result<()> {
    let new_samples: Vec<f32> = {
        let buf = buffer
            .lock()
            .map_err(|_| anyhow!("dictation buffer poisoned"))?;
        let mut offset = processed_offset
            .lock()
            .map_err(|_| anyhow!("dictation processed_offset poisoned"))?;
        if *offset >= buf.len() {
            return Ok(());
        }
        let tail = buf[*offset..].to_vec();
        *offset = buf.len();
        tail
    };

    if new_samples.is_empty() {
        return Ok(());
    }

    let segments = {
        let mut vad = vad
            .lock()
            .map_err(|_| anyhow!("dictation vad poisoned"))?;
        vad.process_audio(&new_samples)?
    };

    if segments.is_empty() {
        return Ok(());
    }

    info!(
        "Dictation: periodic tick processed {} new samples, found {} speech segment(s)",
        new_samples.len(),
        segments.len()
    );

    transcribe_segments_and_accumulate(app, segments, partial_texts, model_ready, initial_prompt)
        .await
}

/// Transcribe each speech segment sequentially (keeps ordering trivial - no need for
/// a reordering structure), append the text to the shared accumulator, and emit the
/// cumulative result so far. Nothing listens for that event yet; it's groundwork for
/// a future live-text HUD.
async fn transcribe_segments_and_accumulate<R: Runtime>(
    app: &AppHandle<R>,
    segments: Vec<SpeechSegment>,
    partial_texts: &std::sync::Mutex<Vec<String>>,
    model_ready: &ModelReadyGate,
    initial_prompt_cell: &tokio::sync::OnceCell<Option<String>>,
) -> Result<()> {
    model_ready.ensure_ready().await.map_err(|e| anyhow!(e))?;
    let initial_prompt = get_initial_prompt(initial_prompt_cell, app).await;

    for segment in segments {
        if segment.samples.is_empty() {
            continue;
        }

        let text = transcribe_speech(app, segment.samples, initial_prompt.clone()).await?;
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            continue;
        }

        info!(
            "Dictation: transcribed chunk ({} chars)",
            trimmed.chars().count()
        );

        let cumulative = {
            let mut texts = partial_texts
                .lock()
                .map_err(|_| anyhow!("dictation partial_texts poisoned"))?;
            texts.push(trimmed);
            texts.join(" ")
        };
        let _ = app.emit("dictation-partial-text", cumulative);
    }

    Ok(())
}

/// Builds the shared-dictionary vocabulary hint at most once per session, the first
/// time any chunk needs it - vocabulary won't change mid-utterance, so there's no
/// value in re-querying the dictionary on every chunk.
async fn get_initial_prompt<R: Runtime>(
    cell: &tokio::sync::OnceCell<Option<String>>,
    app: &AppHandle<R>,
) -> Option<String> {
    cell.get_or_init(|| async {
        let pool = app
            .try_state::<AppState>()
            .map(|s| s.db_manager.pool().clone());
        match pool {
            Some(pool) => dictionary::build_initial_prompt(&pool).await,
            None => None,
        }
    })
    .await
    .clone()
}

/// Transcribe a single chunk of speech samples using whichever engine (Whisper,
/// Parakeet, or a provider) is currently configured.
async fn transcribe_speech<R: Runtime>(
    app: &AppHandle<R>,
    speech: Vec<f32>,
    initial_prompt: Option<String>,
) -> Result<String> {
    let engine = get_or_init_transcription_engine(app)
        .await
        .map_err(|e| anyhow!(e))?;

    let language = super::commands::get_dictation_language_internal();
    let text = match engine {
        TranscriptionEngine::Whisper(engine) => {
            engine
                .transcribe_audio(speech, language, initial_prompt)
                .await?
        }
        TranscriptionEngine::Parakeet(engine) => {
            if initial_prompt.as_ref().is_some_and(|p| !p.is_empty()) {
                warn!(
                    "Dictation: Parakeet engine has no initial_prompt/hotword support - \
                     shared dictionary vocabulary will not influence this transcription"
                );
            }
            engine.transcribe_audio(speech).await?
        }
        TranscriptionEngine::Provider(provider) => {
            provider
                .transcribe(speech, language)
                .await
                .map_err(|e| anyhow!(e.to_string()))?
                .text
        }
    };

    Ok(text)
}
