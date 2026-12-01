use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use anyhow::Result;
use log::{debug, error, info, warn};
#[cfg(target_os = "macos")]
use std::time::Duration;
#[cfg(target_os = "macos")]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::devices::AudioDevice;

use super::recording_state::{RecordingState, AudioChunk};
use super::pipeline::AudioPipelineManager;
use super::stream::AudioStreamManager;
use super::recording_saver::RecordingSaver;
use super::device_monitor::{AudioDeviceMonitor, DeviceEvent};

/// Stream manager type enumeration
pub enum StreamManagerType {
    Standard(AudioStreamManager),
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum RecordingStartError {
    #[error("Failed to initialize speech recognition: {0}")]
    TranscriptionRuntime(#[source] anyhow::Error),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

// ============================================================================
// macOS Core Audio "pre-wake" — ported from feat/audio-device-handling
// (commit 8bf6af8b, with refinements from d266feac + 7107adc7 + a10f8e55).
// ============================================================================
//
// When a macOS Mac has a Bluetooth device as the active audio output, the
// built-in audio hardware unit — and, crucially, the BT audio connection
// itself — can sit in a low-power state where registered IO procs do not
// fire even though `AudioDeviceStart` returned `noErr`. The symptom is a
// 60–90 second "silent" period at recording start (or during a disconnect
// fallback) where the mic is technically capturing but no samples reach
// the pipeline, until something nudges Core Audio back to life.
//
// The workaround, empirically validated by Sujith in the audio-device-
// handling branch: briefly play 300 ms of digital silence through the
// output device by name. The name-based enumeration is itself part of the
// fix ("enumeration wake" — it forces the HAL to bring the device out of
// its idle power state). The subsequent `stream.play()` on the output
// activates the hardware unit fully, at which point the built-in mic's
// IO proc starts firing normally. Total cost: ~300 ms added to recording
// start, ~150 ms added to the disconnect-fallback hot-swap path.

#[cfg(target_os = "macos")]
const AUDIO_WAKE_DURATION: Duration = Duration::from_millis(300);

#[cfg(target_os = "macos")]
const AUDIO_WAKE_SWAP_DURATION: Duration = Duration::from_millis(150);

/// Synchronous implementation of the wake. Must be called from a blocking
/// thread (not directly from async code) because it sleeps 300 ms and does
/// sync cpal I/O. The async wrapper below routes to it via spawn_blocking.
#[cfg(target_os = "macos")]
fn wake_audio_connection_sync(speaker_device_name: &str) -> Result<()> {
    info!("[AUDIO_WAKE] Waking audio via speaker: '{}'", speaker_device_name);

    let host = cpal::default_host();

    let output_device = host.output_devices()?
        .find(|d| d.name().ok().as_deref() == Some(speaker_device_name))
        .ok_or_else(|| anyhow::anyhow!("Output device '{}' not found", speaker_device_name))?;

    let config = output_device.default_output_config()?;
    info!("[AUDIO_WAKE] Output config: {} Hz, {} channels",
          config.sample_rate().0, config.channels());

    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => {
            output_device.build_output_stream(
                &config.into(),
                |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    for sample in data.iter_mut() { *sample = 0.0; }
                },
                |err| error!("[AUDIO_WAKE] Output stream error: {}", err),
                None,
            )?
        }
        cpal::SampleFormat::I16 => {
            // BT HFP mode frequently picks I16 for the output config — without
            // this branch the wake would error out exactly when we need it most.
            output_device.build_output_stream(
                &config.into(),
                |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    for sample in data.iter_mut() { *sample = 0; }
                },
                |err| error!("[AUDIO_WAKE] Output stream error: {}", err),
                None,
            )?
        }
        format => {
            return Err(anyhow::anyhow!("Unsupported sample format: {:?}", format));
        }
    };

    stream.play()?;
    info!("[AUDIO_WAKE] Playing silence for {} ms to wake audio connection...", AUDIO_WAKE_DURATION.as_millis());
    std::thread::sleep(AUDIO_WAKE_DURATION);
    drop(stream);
    info!("[AUDIO_WAKE] Audio wake completed");

    Ok(())
}

/// Async wrapper around `wake_audio_connection_sync`. Used at recording start
/// so the 300 ms sleep doesn't block the tokio runtime. Non-fatal — the caller
/// should log the error and proceed if this fails; recording will still work,
/// it just may have the 60-90s silent startup on BT.
#[cfg(target_os = "macos")]
pub(super) async fn wake_audio_connection(speaker_device_name: &str) -> Result<()> {
    let name = speaker_device_name.to_string();
    tokio::task::spawn_blocking(move || {
        wake_audio_connection_sync(&name)
    }).await.map_err(|e| anyhow::anyhow!("Join error: {}", e))?
}

/// Public async wake for use by the disconnect-fallback hot-swap path in
/// `recording_commands.rs::trigger_mic_fallback_to_default`.
///
/// Differences from the start-time wake:
///   - Shorter 150 ms sleep to minimize fallback latency (the window of no
///     audio between primary death and secondary-taking-over)
///   - Falls back to the system default output if the named device isn't
///     found (e.g. the original BT output just disappeared, and we're
///     waking the MacBook speakers instead)
///   - Still handles both F32 and I16 sample formats for robustness
#[cfg(target_os = "macos")]
pub async fn wake_audio_connection_for_swap(speaker_device_name: &str) -> Result<()> {
    let name = speaker_device_name.to_string();
    tokio::task::spawn_blocking(move || {
        info!("[AUDIO_WAKE] Hot-swap wake via speaker: '{}'", name);
        let host = cpal::default_host();
        // Try the specified device first, fall back to default output. During
        // a BT disconnect the original output device name may no longer
        // enumerate, so the fallback is what actually runs in practice.
        let (output_device, config) = host.output_devices()?
            .find(|d| d.name().ok().as_deref() == Some(&*name))
            .and_then(|d| d.default_output_config().ok().map(|c| (d, c)))
            .or_else(|| {
                info!("[AUDIO_WAKE] '{}' not found or config failed — using default output device", name);
                host.default_output_device()
                    .and_then(|d| d.default_output_config().ok().map(|c| (d, c)))
            })
            .ok_or_else(|| anyhow::anyhow!("No output device available for wake"))?;
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => {
                output_device.build_output_stream(
                    &config.into(),
                    |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                        for sample in data.iter_mut() { *sample = 0.0; }
                    },
                    |err| error!("[AUDIO_WAKE] Hot-swap wake error: {}", err),
                    None,
                )?
            }
            cpal::SampleFormat::I16 => {
                output_device.build_output_stream(
                    &config.into(),
                    |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                        for sample in data.iter_mut() { *sample = 0; }
                    },
                    |err| error!("[AUDIO_WAKE] Hot-swap wake error: {}", err),
                    None,
                )?
            }
            format => {
                return Err(anyhow::anyhow!("Unsupported sample format for wake: {:?}", format));
            }
        };
        stream.play()?;
        std::thread::sleep(AUDIO_WAKE_SWAP_DURATION);
        drop(stream);
        info!("[AUDIO_WAKE] Hot-swap wake completed");
        Ok(())
    }).await.map_err(|e| anyhow::anyhow!("Join error: {}", e))?
}

/// Simplified recording manager that coordinates all audio components
pub struct RecordingManager {
    state: Arc<RecordingState>,
    stream_manager: AudioStreamManager,
    pipeline_manager: AudioPipelineManager,
    recording_saver: RecordingSaver,
    device_monitor: Option<AudioDeviceMonitor>,
    device_event_receiver: Option<mpsc::UnboundedReceiver<DeviceEvent>>,
    // Phase 3: app data dir, needed to place transient mic/system-only diarization
    // sinks under it. Set via `set_app_data_dir` before `start_recording` runs, only
    // by call sites that also detected an online-meeting platform.
    app_data_dir: Option<PathBuf>,
    // Join handles for the transient sink writer tasks (see transient_sink.rs),
    // `Some` only for an active online-meeting recording. Awaited in `stop_recording`
    // so both WAV files are guaranteed finalized on disk before this call returns.
    transient_writer_handles: Option<(JoinHandle<Result<()>>, JoinHandle<Result<()>>)>,
    // Durations captured the moment streams are stopped. `RecordingState::cleanup()` clears
    // its start time, so anything asked afterwards (the saved metadata, the analytics
    // event) would otherwise see `None` / 0.
    final_durations: Option<FinalDurations>,
    // Consent hold: the transient mic/system sinks are created but not started while
    // audio is held, so no speech reaches disk before consent. Started on release.
    pending_transient_sinks: Option<(mpsc::UnboundedReceiver<Vec<f32>>, mpsc::UnboundedReceiver<Vec<f32>>, PathBuf)>,
}

/// Wall-clock, active (pause-free) and paused seconds of a finished recording.
#[derive(Debug, Clone, Copy)]
struct FinalDurations {
    total: f64,
    active: f64,
    paused: f64,
}

// SAFETY: RecordingManager contains types that we've marked as Send
unsafe impl Send for RecordingManager {}

impl RecordingManager {
    /// Create a new recording manager
    pub fn new() -> Self {
        let state = RecordingState::new();
        let stream_manager = AudioStreamManager::new(state.clone());
        let pipeline_manager = AudioPipelineManager::new();
        let (device_monitor, device_event_receiver) = AudioDeviceMonitor::new();

        Self {
            state,
            stream_manager,
            pipeline_manager,
            recording_saver: RecordingSaver::new(),
            device_monitor: Some(device_monitor),
            device_event_receiver: Some(device_event_receiver),
            app_data_dir: None,
            transient_writer_handles: None,
            final_durations: None,
            pending_transient_sinks: None,
        }
    }

    /// Keeps the recording in memory until `release_hold` (see persistence_gate.rs).
    /// Call before `start_recording`. `on_overflow` runs once if the memory cap is hit.
    pub fn set_persistence_hold(&mut self, on_overflow: Arc<dyn Fn() + Send + Sync>) {
        self.recording_saver.set_hold(
            super::persistence_gate::HoldHandle::new(super::persistence_gate::HOLD_CAP_SECONDS),
            on_overflow,
        );
    }

    pub fn hold_handle(&self) -> Option<super::persistence_gate::HoldHandle> {
        self.recording_saver.hold_handle()
    }

    pub fn incremental_saver(
        &self,
    ) -> Option<Arc<tokio::sync::Mutex<super::incremental_saver::IncrementalAudioSaver>>> {
        self.recording_saver.incremental_saver()
    }

    /// Consent given: start the transient sink writers that were waiting for it.
    pub fn start_pending_transient_writers(&mut self) {
        if let Some((mic_rx, sys_rx, dir)) = self.pending_transient_sinks.take() {
            let mic_handle = super::transient_sink::spawn_transient_writer(
                mic_rx,
                dir.join(super::transient_sink::MIC_ONLY_FILENAME),
                48000,
            );
            let sys_handle = super::transient_sink::spawn_transient_writer(
                sys_rx,
                dir.join(super::transient_sink::SYS_ONLY_FILENAME),
                48000,
            );
            self.transient_writer_handles = Some((mic_handle, sys_handle));
        }
    }

    /// The held take is thrown away: forget held transcript text and the waiting
    /// sinks (dropping their receivers frees what they queued).
    pub fn discard_held_side_data(&mut self) {
        self.recording_saver.clear_transcript_segments();
        self.pending_transient_sinks = None;
    }

    // Remove app handle storage for now - will be passed directly when saving

    /// Start recording with specified devices
    ///
    /// On macOS, the command entry points wake audio and verify microphone
    /// access before constructing the manager and calling this method.
    ///
    /// # Arguments
    /// * `microphone_device` - Optional microphone device to use
    /// * `system_device` - Optional system audio device to use
    /// * `auto_save` - Whether to save audio checkpoints (true) or just transcripts/metadata (false)
    pub(crate) async fn start_recording(
        &mut self,
        microphone_device: Option<Arc<AudioDevice>>,
        system_device: Option<Arc<AudioDevice>>,
        auto_save: bool,
    ) -> std::result::Result<mpsc::UnboundedReceiver<AudioChunk>, RecordingStartError> {
        info!("Starting recording manager (auto_save: {})", auto_save);

        // Set up transcription channel
        let (transcription_sender, transcription_receiver) = mpsc::unbounded_channel::<AudioChunk>();
        let (recording_sender, recording_receiver) = mpsc::unbounded_channel::<AudioChunk>();

        // Start recording state first
        self.state.start_recording()?;

        // Get device information for adaptive mixing
        // The pipeline uses device kind (Bluetooth vs Wired) to apply adaptive buffering:
        // - Bluetooth: Larger buffers (80-200ms) to handle jitter
        // - Wired: Smaller buffers (20-50ms) for low latency
        let (mic_name, mic_kind) = if let Some(ref mic) = microphone_device {
            let device_kind = super::device_detection::InputDeviceKind::detect(&mic.name, 512, 48000);
            (mic.name.clone(), device_kind)
        } else {
            ("No Microphone".to_string(), super::device_detection::InputDeviceKind::Unknown)
        };

        let (sys_name, sys_kind) = if let Some(ref sys) = system_device {
            let device_kind = super::device_detection::InputDeviceKind::detect(&sys.name, 512, 48000);
            (sys.name.clone(), device_kind)
        } else {
            ("No System Audio".to_string(), super::device_detection::InputDeviceKind::Unknown)
        };

        // Phase 3: for an online-meeting recording (platform detected + app_data_dir known),
        // feed transient mic-only/system-only WAV sinks so post-hoc diarization can split
        // "Me" from everyone else instead of clustering the mixed signal. Falls back to
        // legacy behavior (all `None`) for local recordings or if either prerequisite is
        // missing - the always-running mixed recording + live transcription are unaffected.
        //
        // The channels are created here, before the pipeline starts, but the writers are
        // only spawned once the saver has initialized the meeting folder (see below) - the
        // saver now starts after the pipeline. Chunks sent in between queue in the
        // unbounded channels, so none are lost.
        let (mic_only_sender, sys_only_sender, sink_receivers) =
            // Call audio captured (a system device) is enough: a Record-button meeting needs the split
            // as much as a detected one, or the person's own voice is never known as theirs.
            if (self.recording_saver.get_platform().is_some() || system_device.is_some()) && self.app_data_dir.is_some() {
                let (mic_tx, mic_rx) = mpsc::unbounded_channel::<Vec<f32>>();
                let (sys_tx, sys_rx) = mpsc::unbounded_channel::<Vec<f32>>();
                (Some(mic_tx), Some(sys_tx), Some((mic_rx, sys_rx)))
            } else {
                (None, None, None)
            };

        // Start the audio processing pipeline with FFmpeg adaptive mixer
        // Pipeline will: 1) Mix mic+system audio with adaptive buffering, 2) Send mixed to recording_sender,
        // 3) Apply VAD and send speech segments to transcription
        if let Err(error) = self.pipeline_manager.start(
            self.state.clone(),
            transcription_sender,
            0, // Ignored - using dynamic sizing internally
            48000, // 48kHz sample rate
            Some(recording_sender), // CRITICAL: Pass recording sender to receive pre-mixed audio
            mic_name,
            mic_kind,
            sys_name,
            sys_kind,
            mic_only_sender,
            sys_only_sender,
        ) {
            self.state.stop_recording();
            return Err(RecordingStartError::TranscriptionRuntime(error));
        }

        self.recording_saver
            .start_accumulation(auto_save, self.app_data_dir.clone(), recording_receiver);
        self.recording_saver.set_device_info(
            microphone_device.as_ref().map(|d| d.name.clone()),
            system_device.as_ref().map(|d| d.name.clone())
        );

        // Now that the saver has initialized the meeting folder, start the transient
        // writers that drain the sink channels created above. If the folder is unknown
        // the receivers drop here and the pipeline's sends become no-ops.
        if let Some((mic_rx, sys_rx)) = sink_receivers {
            let meeting_folder_name = self
                .recording_saver
                .get_meeting_folder()
                .and_then(|f| f.file_name())
                .map(|n| n.to_string_lossy().to_string());
            if let (Some(app_data_dir), Some(folder_name)) =
                (self.app_data_dir.clone(), meeting_folder_name)
            {
                let dir = super::transient_sink::transient_dir(&app_data_dir, &folder_name);
                if self.recording_saver.hold_handle().is_some() {
                    // Held for consent: nothing is written until release.
                    self.pending_transient_sinks = Some((mic_rx, sys_rx, dir));
                } else {
                    let mic_handle = super::transient_sink::spawn_transient_writer(
                        mic_rx,
                        dir.join(super::transient_sink::MIC_ONLY_FILENAME),
                        48000,
                    );
                    let sys_handle = super::transient_sink::spawn_transient_writer(
                        sys_rx,
                        dir.join(super::transient_sink::SYS_ONLY_FILENAME),
                        48000,
                    );
                    self.transient_writer_handles = Some((mic_handle, sys_handle));
                }
            }
        }

        // Give the pipeline a moment to fully initialize before starting streams
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

        // Start audio streams - they send RAW unmixed chunks to pipeline for mixing
        // Pipeline handles mixing and distribution to both recording and transcription
        self.stream_manager.start_streams(microphone_device.clone(), system_device.clone(), None).await?;

        // Start device monitoring to detect disconnects
        if let Some(ref mut monitor) = self.device_monitor {
            if let Err(e) = monitor.start_monitoring(microphone_device, system_device) {
                warn!("Failed to start device monitoring: {}", e);
                // Non-fatal - continue without monitoring
            } else {
                info!("✅ Device monitoring started");
            }
        }

        info!("Recording manager started successfully with {} active streams",
               self.stream_manager.active_stream_count());

        Ok(transcription_receiver)
    }

    /// Stop recording streams without saving (for use when waiting for transcription)
    pub async fn stop_streams_only(&mut self) -> Result<()> {
        info!("Stopping recording streams only");

        // Stop device monitoring
        if let Some(ref mut monitor) = self.device_monitor {
            monitor.stop_monitoring().await;
        }

        // Stop recording state first
        self.state.stop_recording();

        // Stop audio streams
        if let Err(e) = self.stream_manager.stop_streams() {
            error!("Error stopping audio streams: {}", e);
        }

        // Stop audio pipeline
        if let Err(e) = self.pipeline_manager.stop().await {
            error!("Error stopping audio pipeline: {}", e);
        }

        // Phase 3: the pipeline is fully stopped (and dropped) above, which closes the
        // transient sink channels - await the writer tasks so both WAV files are
        // guaranteed finalized on disk before this call returns.
        self.finalize_transient_writers().await;

        debug!("Recording streams stopped successfully");
        Ok(())
    }

    /// Await the transient mic-only/system-only sink writer tasks (if an online-meeting
    /// recording started them), so their WAV files are fully finalized on disk. No-op for
    /// legacy/local recordings, where `transient_writer_handles` was never set.
    async fn finalize_transient_writers(&mut self) {
        if let Some((mic_handle, sys_handle)) = self.transient_writer_handles.take() {
            match mic_handle.await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => error!("Transient mic-only writer failed: {}", e),
                Err(e) => error!("Transient mic-only writer task panicked: {}", e),
            }
            match sys_handle.await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => error!("Transient system-only writer failed: {}", e),
                Err(e) => error!("Transient system-only writer task panicked: {}", e),
            }
        }
    }

    /// Stop streams and force immediate pipeline flush to process all accumulated audio
    pub async fn stop_streams_and_force_flush(&mut self) -> Result<()> {
        info!("🚀 Stopping recording streams with IMMEDIATE pipeline flush");

        // Capture durations and the end time now: everything below (device monitor,
        // flush, and the transcription drain the caller does next) can take a while and
        // must not count towards the meeting, and `cleanup()` erases the start time.
        if let (Some(total), Some(active)) = (
            self.state.get_recording_duration(),
            self.state.get_active_recording_duration(),
        ) {
            let durations = FinalDurations {
                total,
                active,
                paused: (total - active).max(0.0),
            };
            info!(
                "Recording lasted {:.1}s ({:.1}s active, {:.1}s paused)",
                durations.total, durations.active, durations.paused
            );
            self.final_durations = Some(durations);
        }
        self.recording_saver.mark_stopped();

        // CRITICAL: Stop device monitor FIRST to prevent continuous WASAPI polling on Windows
        // This fixes the slow shutdown issue where device enumeration runs for 90+ seconds
        if let Some(ref mut monitor) = self.device_monitor {
            info!("Stopping device monitor first...");
            monitor.stop_monitoring().await;
        }

        // Stop recording state first - this clears device references
        self.state.stop_recording();

        // Stop audio streams immediately
        if let Err(e) = self.stream_manager.stop_streams() {
            error!("Error stopping audio streams: {}", e);
        }

        // CRITICAL: Force pipeline to flush ALL accumulated audio before stopping
        debug!("💨 Forcing pipeline to flush accumulated audio immediately");
        if let Err(e) = self.pipeline_manager.force_flush_and_stop().await {
            error!("Error during force flush: {}", e);
        }

        // Phase 3: pipeline is stopped, so the transient sink channels (if any) are
        // closed - await the writer tasks so both WAV files are finalized on disk
        // before this call returns (and before diarization can be triggered).
        self.finalize_transient_writers().await;

        // CRITICAL: Full cleanup to release all Arc references and resources
        // This ensures microphone is released even if Drop is delayed
        self.state.cleanup();

        info!("✅ Recording streams stopped with immediate flush completed");
        Ok(())
    }

    /// Save recording after transcription is complete
    pub async fn save_recording_only<R: tauri::Runtime>(&mut self, app: &tauri::AppHandle<R>) -> Result<()> {
        debug!("Saving recording with transcript chunks");

        // Active recording duration. The state's own start time is already gone by now
        // (`cleanup()` ran when the streams stopped), so this reads the value captured then.
        let recording_duration = self.get_active_recording_duration();
        match recording_duration {
            Some(seconds) => info!("Recording duration: {:.1}s active", seconds),
            None => warn!("Recording duration unavailable; metadata will fall back to the last transcript segment"),
        }

        // Save the recording with actual duration
        match self.recording_saver.stop_and_save(app, recording_duration).await {
            Ok(Some(file_path)) => {
                info!("Recording saved successfully to: {}", file_path);
            }
            Ok(None) => {
                debug!("Recording not saved (auto-save disabled or no audio data)");
            }
            Err(e) => {
                error!("Failed to save recording: {}", e);
                // Don't fail the stop operation if saving fails
            }
        }

        debug!("Recording save operation completed");
        Ok(())
    }

    /// Stop recording and save audio (legacy method)
    pub async fn stop_recording<R: tauri::Runtime>(&mut self, app: &tauri::AppHandle<R>) -> Result<()> {
        info!("Stopping recording manager");

        // Get recording duration BEFORE stopping (important!)
        let recording_duration = self.state.get_active_recording_duration();
        info!("Recording duration before stop: {:?}s", recording_duration);

        // Stop recording state first
        self.state.stop_recording();

        // Stop audio streams
        if let Err(e) = self.stream_manager.stop_streams() {
            error!("Error stopping audio streams: {}", e);
        }

        // Stop audio pipeline
        if let Err(e) = self.pipeline_manager.stop().await {
            error!("Error stopping audio pipeline: {}", e);
        }

        // Save the recording with actual duration
        match self.recording_saver.stop_and_save(app, recording_duration).await {
            Ok(Some(file_path)) => {
                info!("Recording saved successfully to: {}", file_path);
            }
            Ok(None) => {
                info!("Recording not saved (auto-save disabled or no audio data)");
            }
            Err(e) => {
                error!("Failed to save recording: {}", e);
                // Don't fail the stop operation if saving fails
            }
        }

        info!("Recording manager stopped");
        Ok(())
    }

    /// Get recording stats from the saver
    pub fn get_recording_stats(&self) -> (usize, u32) {
        self.recording_saver.get_stats()
    }

    /// Check if currently recording
    pub fn is_recording(&self) -> bool {
        self.state.is_recording()
    }

    /// Pause the current recording session
    pub fn pause_recording(&self) -> Result<()> {
        info!("Pausing recording");
        self.state.pause_recording()
    }

    /// Resume the current recording session
    pub fn resume_recording(&self) -> Result<()> {
        info!("Resuming recording");
        self.state.resume_recording()
    }

    /// Check if recording is currently paused
    pub fn is_paused(&self) -> bool {
        self.state.is_paused()
    }

    /// Check if recording is active (recording and not paused)
    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }

    /// Get recording statistics
    pub fn get_stats(&self) -> super::recording_state::RecordingStats {
        self.state.get_stats()
    }

    /// Get recording duration
    pub fn get_recording_duration(&self) -> Option<f64> {
        self.state
            .get_recording_duration()
            .or_else(|| self.final_durations.map(|d| d.total))
    }

    /// Get active recording duration (excluding pauses)
    pub fn get_active_recording_duration(&self) -> Option<f64> {
        self.state
            .get_active_recording_duration()
            .or_else(|| self.final_durations.map(|d| d.active))
    }

    /// Get total pause duration
    pub fn get_total_pause_duration(&self) -> f64 {
        match self.final_durations {
            Some(d) => d.paused,
            None => self.state.get_total_pause_duration(),
        }
    }

    /// Get current pause duration if paused
    pub fn get_current_pause_duration(&self) -> Option<f64> {
        self.state.get_current_pause_duration()
    }

    /// Get error information
    pub fn get_error_info(&self) -> (u32, Option<super::recording_state::AudioError>) {
        (self.state.get_error_count(), self.state.get_last_error())
    }

    /// Get active stream count
    pub fn active_stream_count(&self) -> usize {
        self.stream_manager.active_stream_count()
    }

    /// Set error callback for handling errors
    pub fn set_error_callback<F>(&self, callback: F)
    where
        F: Fn(&super::recording_state::AudioError) + Send + Sync + 'static,
    {
        self.state.set_error_callback(callback);
    }

    /// Check if there's a fatal error
    pub fn has_fatal_error(&self) -> bool {
        self.state.has_fatal_error()
    }

    /// Set the meeting name for this recording session
    pub fn set_meeting_name(&mut self, name: Option<String>) {
        self.recording_saver.set_meeting_name(name);
    }

    /// Set the detected online-meeting platform slug for this recording session
    pub fn set_platform(&mut self, platform: Option<String>) {
        self.recording_saver.set_platform(platform);
    }

    /// Set the app data dir, needed only for online-meeting recordings to place the
    /// transient mic/system-only diarization sinks (see `start_recording`).
    pub fn set_app_data_dir(&mut self, dir: Option<PathBuf>) {
        self.app_data_dir = dir;
    }

    /// Add a structured transcript segment to be saved later
    pub fn add_transcript_segment(&self, segment: super::recording_saver::TranscriptSegment) {
        self.recording_saver.add_transcript_segment(segment);
    }

    /// Add a transcript chunk to be saved later (legacy method)
    pub fn add_transcript_chunk(&self, text: String) {
        self.recording_saver.add_transcript_chunk(text);
    }

    /// Get accumulated transcript segments from current recording session
    /// Used for syncing frontend state after page reload during active recording
    pub fn get_transcript_segments(&self) -> Vec<super::recording_saver::TranscriptSegment> {
        self.recording_saver.get_transcript_segments()
    }

    /// Get meeting name from current recording session
    /// Used for syncing frontend state after page reload during active recording
    pub fn get_meeting_name(&self) -> Option<String> {
        self.recording_saver.get_meeting_name()
    }

    /// Get the detected online-meeting platform slug from current recording session
    pub fn get_platform(&self) -> Option<String> {
        self.recording_saver.get_platform()
    }

    /// Get the real recording start time (RFC3339) from current recording session
    pub fn get_started_at(&self) -> Option<String> {
        self.recording_saver.get_started_at()
    }

    /// Get the real recording end time (RFC3339) from current recording session.
    /// Only populated after `save_recording_only`/`stop_recording` has run.
    pub fn get_ended_at(&self) -> Option<String> {
        self.recording_saver.get_ended_at()
    }

    /// Cleanup all resources without saving
    pub async fn cleanup_without_save(&mut self) {
        if self.is_recording() {
            debug!("Stopping recording without saving during cleanup");

            // Stop recording state first
            self.state.stop_recording();

            // Stop audio streams
            if let Err(e) = self.stream_manager.stop_streams() {
                error!("Error stopping audio streams during cleanup: {}", e);
            }

            // Stop audio pipeline
            if let Err(e) = self.pipeline_manager.stop().await {
                error!("Error stopping audio pipeline during cleanup: {}", e);
            }

            // Phase 3: finalize (and let the next-launch sweep discard) any transient
            // sink files instead of leaving their writer tasks running detached.
            self.finalize_transient_writers().await;
        }
        self.state.cleanup();
    }

    /// Get the meeting folder path (if available)
    /// Returns None if no meeting name was set or folder structure not initialized
    pub fn get_meeting_folder(&self) -> Option<std::path::PathBuf> {
        self.recording_saver.get_meeting_folder().map(|p| p.clone())
    }

    /// Take ownership of the device event receiver for use by a background processor.
    pub fn take_device_event_receiver(&mut self) -> Option<mpsc::UnboundedReceiver<DeviceEvent>> {
        self.device_event_receiver.take()
    }

    /// Take the mic stream OUT for hot-swap (Phase 1) so the caller can tear it
    /// down without holding RECORDING_MANAGER. System audio continues uninterrupted.
    pub fn take_mic_stream_for_swap(&mut self) -> Option<super::stream::AudioStream> {
        self.stream_manager.take_mic_stream()
    }

    /// Set new mic stream and update device state after hot-swap (Phase 3).
    pub fn set_mic_stream_after_swap(
        &mut self,
        stream: super::stream::AudioStream,
        device: Arc<AudioDevice>,
        system_name: Option<String>,
    ) {
        self.stream_manager.set_mic_stream(stream);
        // Notify the device monitor so it tracks the new mic (and updated
        // system output) instead of the dead ones (M8 fix). BT devices like
        // AirPods are often both mic AND speaker — when they disconnect, both
        // monitor entries go stale. `system_name` is the *current* default
        // output, resolved lock-free in Phase 2 by the caller (do_mic_swap)
        // so a CoreAudio stall can't happen under the RECORDING_MANAGER lock;
        // `state.get_system_device()` still holds the pre-swap
        // reference (e.g. AirPods) because we don't mutate system_device
        // during a mic-only hot-swap, which would leave the monitor tracking
        // the dead name and spamming "missing for N checks".
        if let Some(ref monitor) = self.device_monitor {
            monitor.notify_mic_swapped(device.name.clone(), system_name);
        }
        self.state.set_microphone_device(device);
    }

    /// Get reference to recording state for external access
    pub fn get_state(&self) -> &Arc<RecordingState> {
        &self.state
    }
}

impl Default for RecordingManager {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for RecordingManager {
    fn drop(&mut self) {
        // Note: Can't call async cleanup in Drop, but streams have their own Drop implementations
        self.state.cleanup();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod wake_tests {
    use super::*;

    #[test]
    fn wake_fails_gracefully_for_unknown_device() {
        // Nonexistent device name fails at the `find` step — no audio hardware needed.
        // Asserts the wake is non-fatal (returns Err, does not panic).
        assert!(wake_audio_connection_sync("__no_such_device__").is_err());
    }
}

#[cfg(test)]
mod final_duration_tests {
    use super::*;

    // `RecordingState::cleanup()` clears the start time when the streams stop, so what the
    // manager reports afterwards (saved metadata, analytics) must come from the values it
    // captured at that moment.
    #[test]
    fn durations_survive_the_state_cleanup() {
        let mut manager = RecordingManager::new();
        manager.state.start_recording().unwrap();
        assert!(manager.get_recording_duration().is_some());
        assert_eq!(manager.get_total_pause_duration(), 0.0);

        manager.state.cleanup();
        assert_eq!(manager.get_recording_duration(), None);
        assert_eq!(manager.get_active_recording_duration(), None);

        manager.final_durations = Some(FinalDurations { total: 79.0, active: 12.6, paused: 66.4 });
        assert_eq!(manager.get_recording_duration(), Some(79.0));
        assert_eq!(manager.get_active_recording_duration(), Some(12.6));
        assert_eq!(manager.get_total_pause_duration(), 66.4);
    }
}
