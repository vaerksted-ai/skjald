use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use anyhow::{anyhow, Result};
use log::{info, warn};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::audio::stream::AudioStream;
use crate::audio::transcription::{
    get_or_init_transcription_engine, validate_transcription_model_ready, TranscriptionEngine,
};
use crate::audio::vad::ContinuousVadProcessor;
use crate::audio::{default_input_device, AudioChunk, RecordingDeviceType, RecordingState};
use crate::dictionary;
use crate::state::AppState;

/// A single push-to-talk dictation capture, from hotkey-down to hotkey-up.
///
/// Owns a dedicated `RecordingState` (never the shared meeting-recording one) and a
/// mic-only `AudioStream`. Raw samples are buffered as they arrive and run through VAD
/// once, at `stop()`, rather than streamed incrementally - simpler, and fine for
/// short push-to-talk bursts.
pub struct DictationSession {
    state: Arc<RecordingState>,
    stream: AudioStream,
    buffer: Arc<std::sync::Mutex<Vec<f32>>>,
    sample_rate: Arc<AtomicU32>,
    drain_handle: tokio::task::JoinHandle<()>,
    model_ready: JoinHandle<Result<(), String>>,
}

impl DictationSession {
    pub async fn start<R: Runtime>(app: &AppHandle<R>) -> Result<Self> {
        let mic_device = Arc::new(default_input_device()?);
        info!("Dictation: starting session on microphone '{}'", mic_device.name);

        // Dictation bypasses the meeting-recording flow entirely, which is where the
        // configured transcription model (Whisper or Parakeet, per the user's Transcription
        // settings) normally gets lazily loaded on first use. Kick that same provider-aware
        // validation off here in the background, in parallel with mic capture, so the model
        // is (usually already) ready by the time the user releases the hotkey.
        let app_handle = app.clone();
        let model_ready =
            tokio::spawn(async move { validate_transcription_model_ready(&app_handle).await });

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
        let sample_rate = Arc::new(AtomicU32::new(48000));

        let buffer_clone = buffer.clone();
        let sample_rate_clone = sample_rate.clone();
        let drain_handle = tokio::spawn(async move {
            while let Some(chunk) = rx.recv().await {
                sample_rate_clone.store(chunk.sample_rate, Ordering::Relaxed);
                if let Ok(mut buf) = buffer_clone.lock() {
                    buf.extend_from_slice(&chunk.data);
                }
            }
        });

        Ok(Self {
            state,
            stream,
            buffer,
            sample_rate,
            drain_handle,
            model_ready,
        })
    }

    /// Stop capture, run VAD over the buffered utterance, and transcribe any speech found.
    /// Returns an empty string if nothing was said.
    pub async fn stop<R: Runtime>(self, app: &AppHandle<R>) -> Result<String> {
        if let Err(e) = self.stream.stop() {
            warn!("Dictation: error stopping audio stream: {}", e);
        }
        // Dropping the only sender clone (via stop_recording) lets the drain task's
        // rx.recv() return None and exit on its own once queued chunks are flushed.
        self.state.stop_recording();
        let _ = self.drain_handle.await;
        self.state.cleanup();

        let samples = self
            .buffer
            .lock()
            .map_err(|_| anyhow!("dictation buffer poisoned"))?
            .clone();
        if samples.is_empty() {
            return Ok(String::new());
        }

        let input_rate = self.sample_rate.load(Ordering::Relaxed);
        let mut vad = ContinuousVadProcessor::new(input_rate, 1000)?;
        let mut segments = vad.process_audio(&samples)?;
        segments.extend(vad.flush()?);

        let mut speech = Vec::new();
        for segment in &segments {
            speech.extend_from_slice(&segment.samples);
        }

        if speech.is_empty() {
            info!("Dictation: no speech detected");
            return Ok(String::new());
        }

        self.model_ready
            .await
            .map_err(|e| anyhow!("model readiness check panicked: {}", e))?
            .map_err(|e| anyhow!(e))?;

        let pool = app
            .try_state::<AppState>()
            .map(|s| s.db_manager.pool().clone());

        let initial_prompt = match &pool {
            Some(pool) => dictionary::build_initial_prompt(pool).await,
            None => None,
        };

        let engine = get_or_init_transcription_engine(app)
            .await
            .map_err(|e| anyhow!(e))?;

        let language = crate::get_language_preference_internal();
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

        let trimmed = text.trim().to_string();

        Ok(trimmed)
    }
}
