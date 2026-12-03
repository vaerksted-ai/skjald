// audio/recording_commands.rs
//
// Slim Tauri command layer for recording functionality.
// Delegates to transcription and recording modules for actual implementation.

use anyhow::Result;
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use once_cell::sync::Lazy;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinHandle;

use super::{
    recording_manager::RecordingStartError,
    parse_audio_device,
    default_input_device,   // Get default microphone
    default_output_device,  // Get default system audio
    RecordingManager,
};
use super::device_monitor::{DeviceEvent, DeviceMonitorType};

// Import transcription modules
use super::transcription::{
    self,
    reset_speech_detected_flag,
};

// Re-export TranscriptUpdate for backward compatibility
pub use super::transcription::TranscriptUpdate;

// ============================================================================
// GLOBAL STATE
// ============================================================================

// Simple recording state tracking
static IS_RECORDING: AtomicBool = AtomicBool::new(false);

/// True for the whole `stop_recording` tail (manager taken -> `recording-stopped`
/// emitted). `IS_RECORDING` must stay true through the tail — the frontend polls
/// it to keep the stop UI up — so the mic-disconnect fallback checks this flag
/// too, otherwise a fallback queued before Stop retries against a taken manager
/// and surfaces a spurious "Microphone fallback failed" toast.
/// Set by a Stop that came while the app was in the background: the next `stop_recording`
/// saves the audio but leaves transcribing for when the app is opened (iOS does not allow GPU
/// work from a background app, so Whisper cannot run then).
static DEFER_TRANSCRIPTION: AtomicBool = AtomicBool::new(false);

pub fn defer_transcription_on_next_stop() {
    DEFER_TRANSCRIPTION.store(true, Ordering::SeqCst);
}

/// True while a recording runs in cloud mode (record only, uploaded after Stop). Set at start
/// from [`cloud_recording_mode`]; read into the `recording-stopped` payload.
static CLOUD_RECORDING: AtomicBool = AtomicBool::new(false);

/// Cloud was chosen and a connection exists, so this recording is only recorded.
async fn cloud_recording_mode<R: Runtime>(app: &AppHandle<R>) -> bool {
    match app.try_state::<crate::state::AppState>() {
        Some(state) => crate::cloud_run::processor_if_cloud(state.db_manager.pool()).await.is_some(),
        None => false,
    }
}

/// Drains the transcription channel without transcribing, so the pipeline's sends succeed.
fn spawn_discard_sink(mut receiver: tokio::sync::mpsc::UnboundedReceiver<super::recording_state::AudioChunk>) {
    tauri::async_runtime::spawn(async move { while receiver.recv().await.is_some() {} });
}

/// Forgets a deferral that `stop_recording` did not consume (it returned before reaching it, e.g.
/// because the recording had already ended): left set, the next ordinary Stop would skip transcribing.
pub fn clear_deferred_transcription() {
    DEFER_TRANSCRIPTION.store(false, Ordering::SeqCst);
}

static IS_RECORDING_STOPPING: AtomicBool = AtomicBool::new(false);

/// Recording is live and not being torn down — the only state in which the
/// mic-disconnect fallback should run or report.
pub fn recording_live() -> bool {
    IS_RECORDING.load(Ordering::SeqCst) && !IS_RECORDING_STOPPING.load(Ordering::SeqCst)
}

/// Recording is live AND the global manager is still the session `s` belongs to.
/// Used by the mic-disconnect fallback to refuse acting on a *later* recording
/// after a Stop/Start swapped the manager out from under an in-flight task.
///
/// NOTE: this locks `RECORDING_MANAGER`. Never call it while already holding
/// that lock (e.g. inside a `RECORDING_MANAGER.lock()` scope) — the std Mutex
/// is non-reentrant and it would self-deadlock. All current callers invoke it
/// outside any held lock; keep it that way.
fn session_live(s: &Arc<super::RecordingState>) -> bool {
    recording_live()
        && RECORDING_MANAGER
            .lock()
            .unwrap()
            .as_ref()
            .map_or(false, |m| Arc::ptr_eq(m.get_state(), s))
}

/// RAII guard for the stop-tail flag. Sets `IS_RECORDING_STOPPING` true on
/// construction and clears it on Drop — including during unwind — so a panic
/// anywhere in the ~320-line stop tail can't leave the flag stuck true and
/// silently kill the mic-disconnect fallback for every later recording.
///
/// This unwind-clears behaviour depends on `panic = "unwind"` (the default).
/// If a release profile ever sets `panic = "abort"`, Drop won't run on panic
/// and the stuck-flag failure mode returns — add a start-time reset then.
struct StoppingGuard;
impl StoppingGuard {
    fn new() -> Self {
        IS_RECORDING_STOPPING.store(true, Ordering::SeqCst);
        StoppingGuard
    }
}
impl Drop for StoppingGuard {
    fn drop(&mut self) {
        IS_RECORDING_STOPPING.store(false, Ordering::SeqCst);
    }
}

/// Runs `notify` if dropped before `disarm`, i.e. when a start attempt exits early.
///
/// `recording-starting` moves the frontend into its STARTING state. A start that no frontend
/// `invoke` is awaiting (for example one triggered from a meeting-detector notification) has
/// nobody to report the failure back, so without this the UI would stay in STARTING.
struct StartFailureNotifier<F: FnMut()> {
    notify: Option<F>,
}

impl<F: FnMut()> StartFailureNotifier<F> {
    fn new(notify: F) -> Self {
        Self { notify: Some(notify) }
    }

    fn disarm(mut self) {
        self.notify = None;
    }
}

impl<F: FnMut()> Drop for StartFailureNotifier<F> {
    fn drop(&mut self) {
        if let Some(mut notify) = self.notify.take() {
            notify();
        }
    }
}

/// Shared start-path finalize. Both start commands MUST call this so a new
/// start path can't silently ship with a per-session flag left unreset (e.g.
/// the mic-recovery budget already exhausted).
fn finalize_recording_start() {
    info!("🔍 Setting IS_RECORDING to true and resetting SPEECH_DETECTED_EMITTED");
    IS_RECORDING.store(true, Ordering::SeqCst);
    MIC_FALLBACK_FAILED_ATTEMPTS.store(0, Ordering::SeqCst); // fresh mic-recovery budget per session
    reset_speech_detected_flag(); // reset speech-detected emit latch for the new session
}

// Global recording manager and transcription task to keep them alive during recording
static RECORDING_MANAGER: Mutex<Option<RecordingManager>> = Mutex::new(None);

/// Set by `recording_arm_persistence_hold`, consumed (cleared) by the very next
/// start attempt whether or not it succeeds, so a hold can never leak into a
/// recording the frontend did not ask it for.
static PERSISTENCE_HOLD_ARMED: AtomicBool = AtomicBool::new(false);

/// Emitted once if audio held for consent reaches its memory cap and is dropped.
/// The frontend should end the take (discard).
pub const HOLD_OVERFLOW_EVENT: &str = "recording-persistence-hold-overflow";

/// Applies an armed hold to a fresh manager (before `start_recording`).
fn apply_persistence_hold<R: Runtime>(app: &AppHandle<R>, manager: &mut RecordingManager, armed: bool) {
    // Call audio from the iOS broadcast extension reaches disk (the shared ring) only past consent:
    // not while a hold is armed, and again once it is released. Set before the streams start.
    super::ios_broadcast::allow_capture(!armed);
    if !armed {
        return;
    }
    let app = app.clone();
    manager.set_persistence_hold(Arc::new(move || {
        let _ = app.emit(
            HOLD_OVERFLOW_EVENT,
            serde_json::json!({ "capSeconds": super::persistence_gate::HOLD_CAP_SECONDS }),
        );
    }));
    info!("Recording will be held in memory until consent is confirmed");
}
static TRANSCRIPTION_TASK: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

// Listener ID for proper cleanup - prevents microphone from staying active after recording stops
static TRANSCRIPT_LISTENER_ID: Mutex<Option<tauri::EventId>> = Mutex::new(None);

/// Serializes `stop_recording`. `IS_RECORDING` stays true for the whole stop tail, so a
/// second Stop that arrives mid-tail (the tray or the meeting detector while the in-app
/// stop is still draining transcripts) would pass the "is recording" check, find the
/// manager already taken, and run the tail a second time: unloading the model under the
/// workers that are still finishing, and emitting a stop event with no folder or times.
/// Waiting here instead means the second caller sees a finished stop and returns as
/// "not active".
static STOP_LOCK: Lazy<AsyncMutex<()>> = Lazy::new(|| AsyncMutex::new(()));

/// `transcript-update` segments that arrive while a stop is draining. `stop_recording`
/// takes the manager out of `RECORDING_MANAGER` before it waits for the workers, so the
/// listener has nowhere to put the last chunks' text; it parks them here and the stop
/// tail moves them into the manager before the transcript file is written.
static STOP_TAIL_SEGMENTS: Mutex<Vec<crate::audio::recording_saver::TranscriptSegment>> =
    Mutex::new(Vec::new());

/// Feed one `transcript-update` event payload to the recording saver, so
/// `transcripts.json` and the reload sync see every segment.
fn record_transcript_update(payload: &str) {
    let Ok(update) = serde_json::from_str::<TranscriptUpdate>(payload) else {
        return;
    };
    let segment = crate::audio::recording_saver::TranscriptSegment {
        id: format!("seg_{}", update.sequence_id),
        text: update.text.clone(),
        audio_start_time: update.audio_start_time,
        audio_end_time: update.audio_end_time,
        duration: update.duration,
        display_time: update.timestamp.clone(), // Use wall-clock timestamp for display
        confidence: update.confidence,
        sequence_id: update.sequence_id,
    };

    if let Ok(manager_guard) = RECORDING_MANAGER.lock() {
        if let Some(manager) = manager_guard.as_ref() {
            manager.add_transcript_segment(segment);
            return;
        }
    }

    // No manager in the global: a stop has taken it and is draining the workers.
    if IS_RECORDING_STOPPING.load(Ordering::SeqCst) {
        if let Ok(mut parked) = STOP_TAIL_SEGMENTS.lock() {
            parked.push(segment);
        }
    }
}

const TRANSCRIPTION_RUNTIME_START_ERROR_CODE: &str =
    "TRANSCRIPTION_RUNTIME_INITIALIZATION_FAILED";
const TRANSCRIPTION_RUNTIME_USER_MESSAGE: &str = "Speech recognition could not initialize. Restart Skjald. If the problem continues, repair or reinstall the app.";

// ============================================================================
// PUBLIC TYPES
// ============================================================================

#[derive(Debug, Deserialize)]
pub struct RecordingArgs {
    pub save_path: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct TranscriptionStatus {
    pub chunks_in_queue: usize,
    pub is_processing: bool,
    pub last_activity_ms: u64,
}

fn map_recording_start_error<R: Runtime>(
    app: &AppHandle<R>,
    error: RecordingStartError,
) -> String {
    crate::tray::update_tray_menu(app);

    match error {
        RecordingStartError::TranscriptionRuntime(source) => {
            error!("Failed to initialize speech recognition: {source:#}");
            let error = RecordingStartError::TranscriptionRuntime(source);
            if let Err(emit_error) = app.emit("transcription-error", serde_json::json!({
                "error": error.to_string(),
                "userMessage": TRANSCRIPTION_RUNTIME_USER_MESSAGE,
                "actionable": false,
                "phase": "startup"
            })) {
                error!("Failed to emit transcription runtime startup error: {emit_error}");
            }
            TRANSCRIPTION_RUNTIME_START_ERROR_CODE.to_string()
        }
        RecordingStartError::Other(error) => format!("Failed to start recording: {error}"),
    }
}

// ============================================================================
// DEVICE RESOLUTION
// ============================================================================

/// Resolve the microphone to record with: requested device (if it actually
/// enumerates) → system default → none (system-audio-only recording).
///
/// The device picker has no "no microphone" option: choosing "Default
/// Microphone" sends `None`, so `None` here means "use the system default",
/// NOT "record without a mic". A specifically-requested mic that isn't in
/// cpal's current enumeration (a stale saved device, or a Continuity
/// "iPhone Microphone" that isn't available right now) is downgraded to the
/// system default — the same `default_input_device()` helper the
/// mid-recording disconnect path uses — so start never hard-fails with
/// "Device not found".
///
/// Emits at most one event per call:
/// - `mic-device-switched` — a specific mic was requested but unavailable,
///   and we fell back to the default (reuses the existing frontend listener).
/// - `mic-unavailable` — no usable mic at all; recording proceeds with
///   system audio only. If system audio is also unavailable, start_streams'
///   own guard reports it.
/// Resolving `None` to the default is the user's actual choice, so it's silent.
///
/// ponytail: sync pre-flight substitution (matches Pro), not catch-and-retry —
/// stream.rs keeps its hard-fail as the last line of defense. cpal calls
/// block briefly either way.
fn resolve_mic_or_default<R: Runtime>(
    app: &AppHandle<R>,
    requested_name: Option<&str>,
) -> Option<Arc<super::AudioDevice>> {
    use cpal::traits::{DeviceTrait, HostTrait};

    let requested_specific = requested_name.is_some();

    if let Some(name) = requested_name {
        match parse_audio_device(name) {
            Ok(device) => {
                let exists = cpal::default_host()
                    .input_devices()
                    .map(|mut it| it.any(|d| d.name().map(|n| n == device.name).unwrap_or(false)))
                    .unwrap_or(false);
                if exists {
                    info!("✅ Using requested microphone: '{}'", device.name);
                    return Some(Arc::new(device));
                }
                warn!(
                    "⚠️ Requested mic '{}' not enumerated — falling back to system default",
                    device.name
                );
            }
            Err(e) => {
                warn!(
                    "⚠️ Requested mic '{}' not available: {} — falling back to system default",
                    name, e
                );
            }
        }
    }

    match default_input_device() {
        Ok(device) => {
            info!("✅ Using default microphone: '{}'", device.name);
            if requested_specific {
                // Tell the user their selected mic wasn't available and which
                // mic is actually recording. Reuses the mic-device-switched
                // listener the disconnect path wires up.
                let _ = app.emit(
                    "mic-device-switched",
                    serde_json::json!({ "device_name": device.name }),
                );
            }
            Some(Arc::new(device))
        }
        Err(e) => {
            warn!("❌ No microphone available: {} — recording system audio only", e);
            let _ = app.emit("mic-unavailable", serde_json::json!({}));
            None
        }
    }
}

/// System-audio analog of `resolve_mic_or_default`: `Some(name)` -> parse it,
/// falling back to the default output if unparseable; `None` ("Default System
/// Audio" in the UI) -> default output. Returns `None` only when no output
/// device exists — system audio is optional, mic-only recording proceeds.
///
/// ponytail: no cpal enumeration check (unlike the mic helper) — Linux system
/// devices are Pulse/ALSA monitor *inputs* tagged Output, so output_devices()
/// would false-negative them. stream.rs still hard-fails on a missing device.
#[cfg_attr(target_os = "ios", allow(unreachable_code))]
fn resolve_system_or_default(requested_name: Option<&str>) -> Option<Arc<super::AudioDevice>> {
    // iOS: no system-audio device exists. Other apps' audio comes from the broadcast extension
    // when this build has it (the stream idles as silence until the person starts a broadcast);
    // otherwise recording is mic-only.
    #[cfg(target_os = "ios")]
    {
        let _ = requested_name;
        return super::ios_broadcast::system_device();
    }
    if let Some(name) = requested_name {
        match parse_audio_device(name) {
            Ok(device) => {
                info!("✅ Using requested system audio: '{}'", device.name);
                return Some(Arc::new(device));
            }
            Err(e) => warn!(
                "⚠️ Requested system audio '{}' not available: {} — falling back to system default",
                name, e
            ),
        }
    }

    match default_output_device() {
        Ok(device) => {
            info!("✅ Using default system audio: '{}'", device.name);
            Some(Arc::new(device))
        }
        Err(e) => {
            warn!("⚠️ No system audio available: {} — recording will continue with microphone only", e);
            None
        }
    }
}

/// Wake idle audio hardware before checking microphone callbacks, and finish
/// validation before creating any recording resources.
#[cfg(target_os = "macos")]
async fn prepare_audio_for_recording(
    system_device: Option<&super::AudioDevice>,
) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait};

    let wake_name = system_device
        .map(|s| s.name.clone())
        .or_else(|| {
            cpal::default_host()
                .default_output_device()
                .and_then(|d| d.name().ok())
        });
    if let Some(name) = wake_name {
        if let Err(e) = super::recording_manager::wake_audio_connection(&name).await {
            warn!("[AUDIO_WAKE] Wake failed: {} — proceeding anyway", e);
        }
    }

    if let Err(e) = super::devices::verify_microphone_access().await {
        error!("Microphone access verification failed: {}", e);
        return Err(format!("Microphone access required: {}", e));
    }
    Ok(())
}

// ============================================================================
// RECORDING COMMANDS
// ============================================================================

/// Start recording with default devices
pub async fn start_recording<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    start_recording_with_meeting_name(app, None).await
}

/// Start recording with default devices and optional meeting name
pub async fn start_recording_with_meeting_name<R: Runtime>(
    app: AppHandle<R>,
    meeting_name: Option<String>,
) -> Result<(), String> {
    start_recording_with_meeting_and_platform(app, meeting_name, None).await
}

/// Start recording with default devices, optional meeting name, and optional detected
/// online-meeting platform. `platform` is `Some` only when this recording was started
/// from a `meeting_detector` notification click; it's persisted (as a lowercase slug)
/// through to `meetings.platform` and gates Phase 3's mic/system diarization split.
pub async fn start_recording_with_meeting_and_platform<R: Runtime>(
    app: AppHandle<R>,
    meeting_name: Option<String>,
    platform: Option<crate::meeting_detector::MeetingPlatform>,
) -> Result<(), String> {
    let hold_armed = PERSISTENCE_HOLD_ARMED.swap(false, Ordering::SeqCst);
    if !IS_RECORDING.load(Ordering::SeqCst) {
        super::recording_extras::reset();
        crate::recording_health::reset_recording_language();
    }
    info!(
        "Starting recording with default devices, meeting: {:?}, platform: {:?}",
        meeting_name,
        platform.map(|p| p.as_slug())
    );

    let engine_lifecycle_guard = super::common::acquire_engine_lifecycle_lock().await;

    // Check if already recording
    let current_recording_state = IS_RECORDING.load(Ordering::SeqCst);
    info!("🔍 IS_RECORDING state check: {}", current_recording_state);
    if current_recording_state {
        return Err("Recording already in progress".to_string());
    }

    if let Err(error) = crate::ensure_onnx_runtime_available() {
        return Err(map_recording_start_error(
            &app,
            RecordingStartError::TranscriptionRuntime(error),
        ));
    }

    // Validate that transcription models are available before starting recording
    info!("🔍 Validating transcription model availability before starting recording...");
    // Skjald Cloud: the audio is uploaded after Stop, so nothing is transcribed (and no model is
    // needed) while recording.
    let cloud_mode = cloud_recording_mode(&app).await;
    if let Err(validation_error) = if cloud_mode {
        Ok(())
    } else {
        transcription::validate_transcription_model_ready(&app).await
    } {
        error!("Model validation failed: {}", validation_error);

        // Emit error event for frontend - actionable: false to show toast instead of modal
        // (download progress is already shown in top-right toast)
        let _ = app.emit("transcription-error", serde_json::json!({
            "error": validation_error,
            "userMessage": format!("Recording cannot start: {}", validation_error),
            "actionable": false,
            "phase": "startup"
        }));

        return Err(validation_error);
    }
    info!("✅ Transcription model validation passed");

    // Notify frontend that startup has begun (surfaces STARTING state)
    app.emit("recording-starting", serde_json::json!({
        "message": "Recording initialization started"
    })).map_err(|e| e.to_string())?;
    let app_for_start_failure = app.clone();
    let start_failure_notifier = StartFailureNotifier::new(move || {
        let _ = app_for_start_failure.emit("recording-start-failed", serde_json::json!({
            "message": "Recording failed to start"
        }));
    });

    // Belt-and-suspenders re-trigger of the app-startup diarization model
    // prefetch (idempotent, cheap no-op once already downloaded) -- covers
    // first-run-after-install where recording starts before startup's
    // background download finishes.
    if !super::diarization::is_diarization_models_ready() {
        let app_handle_for_diarization_prefetch = app.clone();
        tauri::async_runtime::spawn(async move {
            super::diarization::prefetch_diarization_models(&app_handle_for_diarization_prefetch)
                .await;
        });
    }

    // Load recording preferences to get auto_save AND device preferences
    let (auto_save, preferred_mic_name, preferred_system_name) =
        match super::recording_preferences::load_recording_preferences(&app).await {
            Ok(prefs) => {
                info!("📋 Loaded recording preferences: auto_save={}, preferred_mic={:?}, preferred_system={:?}",
                      prefs.auto_save, prefs.preferred_mic_device, prefs.preferred_system_device);
                (prefs.auto_save, prefs.preferred_mic_device, prefs.preferred_system_device)
            }
            Err(e) => {
                warn!("Failed to load recording preferences, using defaults: {}", e);
                (true, None, None)
            }
        };

    #[cfg(not(target_os = "macos"))]
    let microphone_device = resolve_mic_or_default(&app, preferred_mic_name.as_deref());

    let system_device = resolve_system_or_default(preferred_system_name.as_deref());

    #[cfg(target_os = "macos")]
    prepare_audio_for_recording(system_device.as_deref()).await?;

    #[cfg(target_os = "macos")]
    let microphone_device = resolve_mic_or_default(&app, preferred_mic_name.as_deref());

    // Async-first approach - no more blocking operations!
    info!("🚀 Starting async recording initialization");

    // Create new recording manager only after startup validation succeeds
    let mut manager = RecordingManager::new();

    // Always ensure a meeting name is set so incremental saver initializes
    let effective_meeting_name = meeting_name.clone().unwrap_or_else(|| {
        // Example: Meeting - Oct 3, 08:25
        let now = chrono::Local::now();
        format!("Meeting - {}", now.format("%b %-d, %H:%M"))
    });
    manager.set_meeting_name(Some(effective_meeting_name));
    manager.set_platform(platform.map(|p| p.as_slug().to_string()));
    manager.set_app_data_dir(app.path().app_data_dir().ok());
    apply_persistence_hold(&app, &mut manager, hold_armed);

    // Set up error callback
    let app_for_error = app.clone();
    manager.set_error_callback(move |error| {
        let _ = app_for_error.emit("recording-error", error.user_message());
    });

    // Start recording with resolved devices (replaces start_recording_with_defaults_and_auto_save call)
    let transcription_receiver = manager
        .start_recording(microphone_device, system_device, auto_save)
        .await
        .map_err(|error| map_recording_start_error(&app, error))?;

    // Take the device event receiver BEFORE storing manager globally.
    // A background task will process device events (hot-swap) without frontend polling.
    let device_event_receiver = manager.take_device_event_receiver();
    let session = manager.get_state().clone();

    // Store the manager globally to keep it alive
    {
        let mut global_manager = RECORDING_MANAGER.lock().unwrap();
        *global_manager = Some(manager);
    }

    // Spawn background device event processor (mic-disconnect fallback).
    if let Some(receiver) = device_event_receiver {
        spawn_device_event_processor(app.clone(), receiver, session);
    }

    // Flip recording live + reset per-session flags (speech-detected latch,
    // mic-recovery budget). Shared with the other start path — see helper.
    finalize_recording_start();
    drop(engine_lifecycle_guard);
    // The recording is live from here on, so a later error is not a failed start.
    start_failure_notifier.disarm();

    // Start optimized parallel transcription task and store handle
    CLOUD_RECORDING.store(cloud_mode, Ordering::SeqCst);
    if cloud_mode {
        // Record only: the pipeline still hands over speech segments (its VAD also drives the
        // "hard to hear" notice); they are dropped here, nothing is loaded or transcribed.
        spawn_discard_sink(transcription_receiver);
    } else {
        let task_handle = transcription::start_transcription_task(app.clone(), transcription_receiver);
        let mut global_task = TRANSCRIPTION_TASK.lock().unwrap();
        *global_task = Some(task_handle);
    }

    // CRITICAL: Listen for transcript-update events and save to recording manager
    // This enables transcript history persistence for page reload sync
    // Store listener ID for cleanup during stop_recording to ensure microphone is released
    {
        use tauri::Listener;
        let listener_id = app.listen("transcript-update", move |event: tauri::Event| {
            record_transcript_update(event.payload());
        });
        let mut global_listener = TRANSCRIPT_LISTENER_ID.lock().unwrap();
        *global_listener = Some(listener_id);
        info!("✅ Transcript-update event listener registered for history persistence");
    }

    // Emit success event
    app.emit("recording-started", serde_json::json!({
        "message": "Recording started successfully with parallel processing",
        "devices": ["Default Microphone", "Default System Audio"],
        "workers": 3,
        "cloud": cloud_mode
    })).map_err(|e| e.to_string())?;

    // Update tray menu to reflect recording state
    crate::tray::update_tray_menu(&app);

    info!("✅ Recording started successfully with async-first approach");

    Ok(())
}

/// Start recording with specific devices
pub async fn start_recording_with_devices<R: Runtime>(
    app: AppHandle<R>,
    mic_device_name: Option<String>,
    system_device_name: Option<String>,
) -> Result<(), String> {
    start_recording_with_devices_and_meeting(app, mic_device_name, system_device_name, None).await
}

/// Start recording with specific devices and optional meeting name
pub async fn start_recording_with_devices_and_meeting<R: Runtime>(
    app: AppHandle<R>,
    mic_device_name: Option<String>,
    system_device_name: Option<String>,
    meeting_name: Option<String>,
) -> Result<(), String> {
    let hold_armed = PERSISTENCE_HOLD_ARMED.swap(false, Ordering::SeqCst);
    if !IS_RECORDING.load(Ordering::SeqCst) {
        super::recording_extras::reset();
        crate::recording_health::reset_recording_language();
    }
    info!(
        "Starting recording with specific devices: mic={:?}, system={:?}, meeting={:?}",
        mic_device_name, system_device_name, meeting_name
    );

    let engine_lifecycle_guard = super::common::acquire_engine_lifecycle_lock().await;

    // Check if already recording
    let current_recording_state = IS_RECORDING.load(Ordering::SeqCst);
    info!("🔍 IS_RECORDING state check: {}", current_recording_state);
    if current_recording_state {
        return Err("Recording already in progress".to_string());
    }

    if let Err(error) = crate::ensure_onnx_runtime_available() {
        return Err(map_recording_start_error(
            &app,
            RecordingStartError::TranscriptionRuntime(error),
        ));
    }

    // Validate that transcription models are available before starting recording
    info!("🔍 Validating transcription model availability before starting recording...");
    // Skjald Cloud: the audio is uploaded after Stop, so nothing is transcribed (and no model is
    // needed) while recording.
    let cloud_mode = cloud_recording_mode(&app).await;
    if let Err(validation_error) = if cloud_mode {
        Ok(())
    } else {
        transcription::validate_transcription_model_ready(&app).await
    } {
        error!("Model validation failed: {}", validation_error);

        // Emit error event for frontend - actionable: false to show toast instead of modal
        // (download progress is already shown in top-right toast)
        let _ = app.emit("transcription-error", serde_json::json!({
            "error": validation_error,
            "userMessage": format!("Recording cannot start: {}", validation_error),
            "actionable": false,
            "phase": "startup"
        }));

        return Err(validation_error);
    }
    info!("✅ Transcription model validation passed");

    // Notify frontend that startup has begun (surfaces STARTING state)
    app.emit("recording-starting", serde_json::json!({
        "message": "Recording initialization started"
    })).map_err(|e| e.to_string())?;
    let app_for_start_failure = app.clone();
    let start_failure_notifier = StartFailureNotifier::new(move || {
        let _ = app_for_start_failure.emit("recording-start-failed", serde_json::json!({
            "message": "Recording failed to start"
        }));
    });

    // Belt-and-suspenders re-trigger of the app-startup diarization model
    // prefetch (idempotent, cheap no-op once already downloaded) -- covers
    // first-run-after-install where recording starts before startup's
    // background download finishes.
    if !super::diarization::is_diarization_models_ready() {
        let app_handle_for_diarization_prefetch = app.clone();
        tauri::async_runtime::spawn(async move {
            super::diarization::prefetch_diarization_models(&app_handle_for_diarization_prefetch)
                .await;
        });
    }

    #[cfg(not(target_os = "macos"))]
    let mic_device = resolve_mic_or_default(&app, mic_device_name.as_deref());

    let system_device = resolve_system_or_default(system_device_name.as_deref());

    #[cfg(target_os = "macos")]
    prepare_audio_for_recording(system_device.as_deref()).await?;

    #[cfg(target_os = "macos")]
    let mic_device = resolve_mic_or_default(&app, mic_device_name.as_deref());

    // Async-first approach for custom devices - no more blocking operations!
    info!("🚀 Starting async recording initialization with custom devices");

    // Create new recording manager
    let mut manager = RecordingManager::new();

    // Load recording preferences to check auto_save setting
    let auto_save = match super::recording_preferences::load_recording_preferences(&app).await {
        Ok(prefs) => {
            info!("📋 Loaded recording preferences: auto_save={}", prefs.auto_save);
            prefs.auto_save
        }
        Err(e) => {
            warn!("Failed to load recording preferences, defaulting to auto_save=true: {}", e);
            true // Default to saving if preferences can't be loaded
        }
    };

    // Always ensure a meeting name is set so incremental saver initializes
    let effective_meeting_name = meeting_name.clone().unwrap_or_else(|| {
        // Example: Meeting - Oct 3, 08:25
        let now = chrono::Local::now();
        format!("Meeting - {}", now.format("%b %-d, %H:%M"))
    });
    manager.set_meeting_name(Some(effective_meeting_name));
    manager.set_app_data_dir(app.path().app_data_dir().ok());

    apply_persistence_hold(&app, &mut manager, hold_armed);

    // Set up error callback
    let app_for_error = app.clone();
    manager.set_error_callback(move |error| {
        let _ = app_for_error.emit("recording-error", error.user_message());
    });

    // Start recording with specified devices and auto_save setting
    let transcription_receiver = manager
        .start_recording(mic_device, system_device, auto_save)
        .await
        .map_err(|error| map_recording_start_error(&app, error))?;

    // Take the device event receiver BEFORE storing manager globally.
    // A background task will process device events (hot-swap) without frontend polling.
    let device_event_receiver = manager.take_device_event_receiver();
    let session = manager.get_state().clone();

    // Store the manager globally to keep it alive
    {
        let mut global_manager = RECORDING_MANAGER.lock().unwrap();
        *global_manager = Some(manager);
    }

    // Spawn background device event processor (mic-disconnect fallback).
    if let Some(receiver) = device_event_receiver {
        spawn_device_event_processor(app.clone(), receiver, session);
    }

    // Flip recording live + reset per-session flags (speech-detected latch,
    // mic-recovery budget). Shared with the other start path — see helper.
    finalize_recording_start();
    drop(engine_lifecycle_guard);
    // The recording is live from here on, so a later error is not a failed start.
    start_failure_notifier.disarm();

    // Start optimized parallel transcription task and store handle
    CLOUD_RECORDING.store(cloud_mode, Ordering::SeqCst);
    if cloud_mode {
        // Record only: the pipeline still hands over speech segments (its VAD also drives the
        // "hard to hear" notice); they are dropped here, nothing is loaded or transcribed.
        spawn_discard_sink(transcription_receiver);
    } else {
        let task_handle = transcription::start_transcription_task(app.clone(), transcription_receiver);
        let mut global_task = TRANSCRIPTION_TASK.lock().unwrap();
        *global_task = Some(task_handle);
    }

    // CRITICAL: Listen for transcript-update events and save to recording manager
    // This enables transcript history persistence for page reload sync
    // Store listener ID for cleanup during stop_recording to ensure microphone is released
    {
        use tauri::Listener;
        let listener_id = app.listen("transcript-update", move |event: tauri::Event| {
            record_transcript_update(event.payload());
        });
        let mut global_listener = TRANSCRIPT_LISTENER_ID.lock().unwrap();
        *global_listener = Some(listener_id);
        info!("✅ Transcript-update event listener registered for history persistence");
    }

    // Emit success event
    app.emit("recording-started", serde_json::json!({
        "message": "Recording started with custom devices and parallel processing",
        "devices": [
            mic_device_name.unwrap_or_else(|| "Default Microphone".to_string()),
            system_device_name.unwrap_or_else(|| "Default System Audio".to_string())
        ],
        "workers": 3,
        "cloud": cloud_mode
    })).map_err(|e| e.to_string())?;

    // Update tray menu to reflect recording state
    crate::tray::update_tray_menu(&app);

    info!("✅ Recording started with custom devices using async-first approach");

    Ok(())
}

/// Stop recording with optimized graceful shutdown ensuring NO transcript chunks are lost
pub async fn stop_recording<R: Runtime>(
    app: AppHandle<R>,
    _args: RecordingArgs,
) -> Result<(), String> {
    // One stop at a time (see STOP_LOCK). A caller that waited here finds the recording
    // already finished below and returns without touching anything.
    let _stop_lock = STOP_LOCK.lock().await;

    info!(
        "🛑 Starting optimized recording shutdown - ensuring ALL transcript chunks are preserved"
    );

    // Check if recording is active
    if !IS_RECORDING.load(Ordering::SeqCst) {
        info!("Recording was not active");
        return Ok(());
    }

    // Stop ends the microphone session, which is what keeps an iOS app running with the screen
    // locked. Ask for the time to save the take; given back when diarization has finished.
    crate::recording_session::begin_background_work(&app);

    // Emit shutdown progress to frontend
    let _ = app.emit(
        "recording-shutdown-progress",
        serde_json::json!({
            "stage": "stopping_audio",
            "message": "Stopping audio capture...",
            "progress": 20
        }),
    );

    // Mark the stop tail as in progress so a mic-disconnect fallback that was
    // queued before Stop short-circuits instead of retrying against the taken
    // manager. IS_RECORDING itself stays true until the tail completes — the
    // frontend polls it to keep the stop UI up. RAII so a panic in the tail
    // below can't leave the flag stuck true. Set before the manager is taken, so
    // the transcript listener never sees "no manager" without also seeing "stopping".
    let _stopping_guard = StoppingGuard::new();
    STOP_TAIL_SEGMENTS.lock().unwrap().clear();

    // Step 1: Stop audio capture immediately (no more new chunks) with proper error handling
    let manager_for_cleanup = {
        let mut global_manager = RECORDING_MANAGER.lock().unwrap();
        global_manager.take()
    };

    let stop_result = if let Some(mut manager) = manager_for_cleanup {
        // Use FORCE FLUSH to immediately process all accumulated audio - eliminates 30s delay!
        info!("🚀 Using FORCE FLUSH to eliminate pipeline accumulation delays");
        let result = manager.stop_streams_and_force_flush().await;
        // Store manager back for later cleanup
        let manager_for_cleanup = Some(manager);
        (result, manager_for_cleanup)
    } else {
        warn!("No recording manager found to stop");
        (Ok(()), None)
    };

    let (stop_result, manager_for_cleanup) = stop_result;

    match stop_result {
        Ok(_) => {
            info!("✅ Audio streams stopped successfully - no more chunks will be created");
        }
        Err(e) => {
            error!("❌ Failed to stop audio streams: {}", e);
            // Nothing will be saved or diarized, so give the background time (and the screen) back.
            crate::recording_session::end_background_work(&app);
            return Err(format!("Failed to stop audio streams: {}", e)); // _stopping_guard clears on return
        }
    }

    // Step 2: Signal transcription workers to finish processing ALL queued chunks.
    // The transcript-update listener stays registered until they are done: the last
    // chunks' text is produced during this drain and must still reach the saver.
    let _ = app.emit(
        "recording-shutdown-progress",
        serde_json::json!({
            "stage": "processing_transcripts",
            "message": "Processing remaining transcript chunks...",
            "progress": 40
        }),
    );

    // Wait for transcription task with enhanced progress monitoring. There is no cap on how long
    // the drain takes as long as it keeps finishing chunks; see `DRAIN_STALL_LIMIT`.
    let transcription_task = {
        let mut global_task = TRANSCRIPTION_TASK.lock().unwrap();
        global_task.take()
    };

    if DEFER_TRANSCRIPTION.swap(false, Ordering::SeqCst) {
        // The reason is parked first: the first one of a session is the one kept.
        crate::record_flow::failure::record(crate::record_flow::failure::DEFERRED_REASON.to_string());
        // The worker flags its drain a moment after the streams stop; skip as soon as it has.
        for _ in 0..50 {
            if transcription::skip_pending_transcription().is_ok() {
                break;
            }
            tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
        }
    }

    if let Some(task_handle) = transcription_task {
        info!("⏳ Waiting for ALL transcription chunks to be processed (for as long as it keeps making progress, or until the user skips)");

        // Enhanced progress monitoring during shutdown
        let progress_app = app.clone();
        let progress_task = tokio::spawn(async move {
            let last_update = std::time::Instant::now();

            loop {
                tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;

                // Emit periodic progress updates during shutdown
                let elapsed = last_update.elapsed().as_secs();
                let _ = progress_app.emit(
                    "recording-shutdown-progress",
                    serde_json::json!({
                        "stage": "processing_transcripts",
                        "message": format!("Processing transcripts... ({}s elapsed)", elapsed),
                        "progress": 40,
                        "detailed": true,
                        "elapsed_seconds": elapsed
                    }),
                );
            }
        });

        // A long meeting on a machine without a GPU legitimately takes minutes to drain, and the
        // user can skip it, so how long it takes is not what ends the wait. A worker that has
        // stopped finishing chunks is: that is a hang, not a backlog.
        let mut task_handle = task_handle;
        let mut last_completed = transcription::transcription_chunks_completed();
        let mut last_progress = std::time::Instant::now();
        loop {
            match tokio::time::timeout(tokio::time::Duration::from_secs(2), &mut task_handle).await {
                Ok(Ok(())) => {
                    info!("✅ ALL transcription chunks processed successfully - no data lost");
                    break;
                }
                Ok(Err(e)) => {
                    warn!("⚠️ Transcription task completed with error: {:?}", e);
                    // Continue anyway - the worker may have processed most chunks
                    break;
                }
                Err(_) => {
                    let completed = transcription::transcription_chunks_completed();
                    if completed != last_completed {
                        last_completed = completed;
                        last_progress = std::time::Instant::now();
                    } else if last_progress.elapsed() >= DRAIN_STALL_LIMIT {
                        warn!(
                            "⏱️ Transcription has not finished a chunk in {}s, giving up on the rest to prevent an indefinite hang",
                            DRAIN_STALL_LIMIT.as_secs()
                        );
                        // Same as the user pressing Skip: stop what is in flight, count the rest
                        // as untranscribed, and let the frontend say so.
                        let pending_chunks = transcription::skip_pending_transcription().unwrap_or(0);
                        if tokio::time::timeout(tokio::time::Duration::from_secs(30), &mut task_handle)
                            .await
                            .is_err()
                        {
                            warn!("⏱️ Transcription worker did not stop 30s after skipping, abandoning it");
                            task_handle.abort();
                        }
                        crate::record_flow::failure::record_drain_stalled();
                        let _ = app.emit(
                            "transcription-drain-stalled",
                            serde_json::json!({
                                "pending_chunks": pending_chunks,
                                "audio_saved": recording_audio_is_kept(&app).await,
                            }),
                        );
                        break;
                    }
                }
            }
        }

        // Stop progress monitoring
        progress_task.abort();
    } else {
        info!("ℹ️ No transcription task found to wait for");
    }

    // Step 2.5: The workers are done, so no more transcript-update events are coming.
    // Drop the listener (prevents lingering references) and hand the segments it parked
    // during the drain to the manager, so transcripts.json includes them.
    {
        use tauri::Listener;
        if let Some(listener_id) = TRANSCRIPT_LISTENER_ID.lock().unwrap().take() {
            app.unlisten(listener_id);
            info!("✅ Transcript-update listener removed");
        }
    }
    let parked_segments = std::mem::take(&mut *STOP_TAIL_SEGMENTS.lock().unwrap());
    if !parked_segments.is_empty() {
        match manager_for_cleanup.as_ref() {
            Some(manager) => {
                info!(
                    "📝 Adding {} transcript segment(s) produced while stopping",
                    parked_segments.len()
                );
                for segment in parked_segments {
                    manager.add_transcript_segment(segment);
                }
            }
            None => warn!(
                "⚠️ {} transcript segment(s) produced while stopping, but no recording manager to save them to",
                parked_segments.len()
            ),
        }
    }

    // Step 3: Now safely unload Whisper model after ALL chunks are processed
    let _ = app.emit(
        "recording-shutdown-progress",
        serde_json::json!({
            "stage": "unloading_model",
            "message": "Unloading speech recognition model...",
            "progress": 70
        }),
    );

    info!("🧠 All transcript chunks processed. Now safely unloading transcription model...");

    // Determine which provider was used and unload the appropriate model (with timeout)
    let config = match tokio::time::timeout(
        tokio::time::Duration::from_secs(30), // 30 seconds max for DB operation
        crate::api::api::api_get_transcript_config(
            app.clone(),
            app.clone().state(),
            None,
        )
    )
    .await
    {
        Ok(Ok(Some(config))) => Some(config.provider),
        Ok(Ok(None)) => None,
        Ok(Err(e)) => {
            warn!("⚠️ Failed to get transcript config: {:?}", e);
            None
        }
        Err(_) => {
            warn!("⏱️ Transcript config timeout (30s), continuing shutdown");
            None
        }
    };

    if crate::dictation::commands::is_dictation_active() {
        info!("Skipping transcription model unload after meeting stop: dictation session in progress");
    } else {
        match config.as_deref() {
            Some("hviske") => {
                info!("🇩🇰 Unloading hviske model...");
                // Waits for a decode in progress, so not on the async worker.
                let _ = tokio::task::spawn_blocking(|| crate::hviske_engine::HviskeEngine::shared().unload()).await;
            }
            Some("parakeet") => {
                info!("🦜 Unloading Parakeet model...");
                let engine_clone = {
                    let engine_guard = crate::parakeet_engine::commands::PARAKEET_ENGINE
                        .lock()
                        .unwrap();
                    engine_guard.as_ref().cloned()
                };

                if let Some(engine) = engine_clone {
                    let loaded_model = engine.get_current_model().await;
                    let unloaded = engine.unload_model().await;
                    match (loaded_model, unloaded) {
                        (Some(model), true) => {
                            info!("✅ Parakeet model '{}' unloaded successfully", model)
                        }
                        (Some(model), false) => {
                            warn!("⚠️ Failed to unload Parakeet model '{}'", model)
                        }
                        (None, true) => info!("✅ Parakeet model unloaded successfully"),
                        (None, false) => info!("ℹ️ No Parakeet model was loaded - nothing to unload"),
                    }
                } else {
                    warn!("⚠️ No Parakeet engine found to unload model");
                }
            }
            _ => {
                // Default to Whisper
                info!("🎤 Unloading Whisper model...");
                let engine_clone = {
                    let engine_guard = crate::whisper_engine::commands::WHISPER_ENGINE
                        .lock()
                        .unwrap();
                    engine_guard.as_ref().cloned()
                };

                if let Some(engine) = engine_clone {
                    let loaded_model = engine.get_current_model().await;
                    let unloaded = engine.unload_model().await;
                    match (loaded_model, unloaded) {
                        (Some(model), true) => {
                            info!("✅ Whisper model '{}' unloaded successfully", model)
                        }
                        (Some(model), false) => {
                            warn!("⚠️ Failed to unload Whisper model '{}'", model)
                        }
                        (None, true) => info!("✅ Whisper model unloaded successfully"),
                        (None, false) => info!("ℹ️ No Whisper model was loaded - nothing to unload"),
                    }
                } else {
                    warn!("⚠️ No Whisper engine found to unload model");
                }
            }
        }
    }

    // Step 3.5: Track meeting ended analytics with privacy-safe metadata
    // Extract all data from manager BEFORE any async operations to avoid Send issues
    let analytics_data = if let Some(ref manager) = manager_for_cleanup {
        let state = manager.get_state();
        let stats = state.get_stats();

        Some((
            manager.get_recording_duration(),
            manager.get_active_recording_duration().unwrap_or(0.0),
            manager.get_total_pause_duration(),
            manager.get_transcript_segments().len() as u64,
            state.has_fatal_error(),
            state.get_microphone_device().map(|d| d.name.clone()),
            state.get_system_device().map(|d| d.name.clone()),
            stats.chunks_processed,
        ))
    } else {
        None
    };

    // Now perform async analytics tracking without holding manager reference
    if let Some((total_duration, active_duration, pause_duration, transcript_segments_count, had_fatal_error, mic_device_name, sys_device_name, chunks_processed)) = analytics_data {
        info!("📊 Collecting analytics for meeting end");

        // Helper function to classify device type from device name (privacy-safe)
        fn classify_device_type(device_name: &str) -> &'static str {
            let name_lower = device_name.to_lowercase();
            // Check for Bluetooth keywords
            if name_lower.contains("bluetooth")
                || name_lower.contains("airpods")
                || name_lower.contains("beats")
                || name_lower.contains("headphones")
                || name_lower.contains("bt ")
                || name_lower.contains("wireless") {
                "Bluetooth"
            } else {
                "Wired"
            }
        }

        // Get transcription model info (already loaded above for model unload)
        let transcription_config = match crate::api::api::api_get_transcript_config(
            app.clone(),
            app.clone().state(),
            None,
        )
        .await
        {
            Ok(Some(config)) => Some((config.provider, config.model)),
            _ => None,
        };

        let (transcription_provider, transcription_model) = transcription_config
            .unwrap_or_else(|| ("unknown".to_string(), "unknown".to_string()));

        // Get summary model info from API
        let summary_config = match crate::api::api::api_get_model_config(
            app.clone(),
            app.clone().state(),
            None,
        )
        .await
        {
            Ok(Some(config)) => Some((config.provider, config.model)),
            _ => None,
        };

        let (summary_provider, summary_model) = summary_config
            .unwrap_or_else(|| ("unknown".to_string(), "unknown".to_string()));

        // Classify device types (privacy-safe)
        let microphone_device_type = mic_device_name
            .as_ref()
            .map(|name| classify_device_type(name))
            .unwrap_or("Unknown");

        let system_audio_device_type = sys_device_name
            .as_ref()
            .map(|name| classify_device_type(name))
            .unwrap_or("Unknown");

        // Track meeting ended event with privacy-safe data
        match crate::analytics::commands::track_meeting_ended(
            transcription_provider.clone(),
            transcription_model.clone(),
            summary_provider.clone(),
            summary_model.clone(),
            total_duration,
            active_duration,
            pause_duration,
            microphone_device_type.to_string(),
            system_audio_device_type.to_string(),
            chunks_processed,
            transcript_segments_count,
            had_fatal_error,
        )
        .await
        {
            Ok(_) => info!("✅ Analytics tracked successfully for meeting end"),
            Err(e) => warn!("⚠️ Failed to track analytics: {}", e),
        }
    }

    // Step 4: Finalize recording state and cleanup resources safely
    let _ = app.emit(
        "recording-shutdown-progress",
        serde_json::json!({
            "stage": "finalizing",
            "message": "Finalizing recording and cleaning up resources...",
            "progress": 90
        }),
    );

    // Perform final cleanup with the manager if available
    let (meeting_folder, meeting_name, platform, started_at, ended_at) = if let Some(mut manager) = manager_for_cleanup {
        info!("🧹 Performing final cleanup and saving recording data");

        // Extract meeting info BEFORE async operations
        let meeting_folder = manager.get_meeting_folder();
        let meeting_name = manager.get_meeting_name();
        let platform = manager.get_platform();
        let started_at = manager.get_started_at();

        match tokio::time::timeout(
            tokio::time::Duration::from_secs(300), // 5 minutes max for file I/O
            manager.save_recording_only(&app)
        ).await {
            Ok(Ok(_)) => {
                info!("✅ Recording data saved successfully during cleanup");
            }
            Ok(Err(e)) => {
                warn!(
                    "⚠️ Error during recording cleanup (transcripts preserved): {}",
                    e
                );
                // Don't fail shutdown - transcripts are already preserved
            }
            Err(_) => {
                warn!("⏱️ File I/O timeout (5 minutes) reached during save, continuing shutdown");
                // Don't fail shutdown - transcripts are already preserved
            }
        }

        // Read AFTER save_recording_only, which is what actually stamps completed_at
        let ended_at = manager.get_ended_at();

        (meeting_folder, meeting_name, platform, started_at, ended_at)
    } else {
        info!("ℹ️ No recording manager available for cleanup");
        (None, None, None, None, None)
    };

    // Set recording flag to false
    info!("🔍 Setting IS_RECORDING to false");
    IS_RECORDING.store(false, Ordering::SeqCst);
    // IS_RECORDING_STOPPING is cleared by _stopping_guard on scope exit.

    // Step 4.5: Prepare metadata for frontend (NO database save)
    // NOTE: We do NOT save to database here. The frontend will save after all transcripts are displayed.
    // This ensures the user sees all transcripts streaming in before the database save happens.
    let (folder_path_str, meeting_name_str) = match (&meeting_folder, &meeting_name) {
        (Some(path), Some(name)) => (
            Some(path.to_string_lossy().to_string()),
            Some(name.clone()),
        ),
        _ => (None, None),
    };

    info!("📤 Preparing recording metadata for frontend save");
    info!("   folder_path: {:?}", folder_path_str);
    info!("   meeting_name: {:?}", meeting_name_str);

    // Database save removed - frontend will handle this after receiving all transcripts
    info!("ℹ️ Skipping database save in Rust - frontend will save after all transcripts received");

    // Step 5: Complete shutdown
    let _ = app.emit(
        "recording-shutdown-progress",
        serde_json::json!({
            "stage": "complete",
            "message": "Recording stopped successfully",
            "progress": 100
        }),
    );

    // Emit final stop event with folder_path, meeting_name, platform, and the
    // real recording start/end times for frontend to save
    let stopped_payload = serde_json::json!({
        "message": "Recording stopped - frontend will save after all transcripts received",
        "folder_path": folder_path_str,
        "meeting_name": meeting_name_str,
        "platform": platform,
        "started_at": started_at,
        "ended_at": ended_at,
        // True when nothing was transcribed while recording: the audio is uploaded to Skjald
        // Cloud once it is saved (`record_flow::cloud_process`).
        "cloud": CLOUD_RECORDING.swap(false, Ordering::SeqCst)
    });
    // Kept for a webview that was suspended and missed the event (see `stopped_info`).
    crate::recording_session::stopped_info::set(stopped_payload.clone());
    app.emit("recording-stopped", stopped_payload)
        .map_err(|e| e.to_string())?;

    // Update tray menu to reflect stopped state
    crate::tray::update_tray_menu(&app);

    info!("🎉 Recording stopped successfully with ZERO transcript chunks lost");
    Ok(())
}

/// Check if recording is active
pub async fn is_recording() -> bool {
    IS_RECORDING.load(Ordering::SeqCst)
}

/// Get recording statistics
pub async fn get_transcription_status() -> TranscriptionStatus {
    TranscriptionStatus {
        chunks_in_queue: 0,
        is_processing: IS_RECORDING.load(Ordering::SeqCst),
        last_activity_ms: 0,
    }
}

/// What `skip_transcription_drain` tells the frontend, so it can say what happens to the
/// segments that were skipped.
#[derive(Serialize)]
pub struct SkipTranscriptionResult {
    /// Chunks that had not been transcribed yet.
    pub pending_chunks: u64,
    /// Whether the audio of this recording is being kept, i.e. the skipped speech can be
    /// re-transcribed later.
    pub audio_saved: bool,
}

/// "Skip transcription" while a stop is draining the transcription queue. Only valid once
/// the recording has stopped: skipping earlier would silently drop the live transcript.
#[tauri::command]
pub async fn skip_transcription_drain<R: Runtime>(
    app: AppHandle<R>,
) -> Result<SkipTranscriptionResult, String> {
    let pending_chunks = transcription::skip_pending_transcription().map_err(str::to_string)?;
    let audio_saved = recording_audio_is_kept(&app).await;

    Ok(SkipTranscriptionResult {
        pending_chunks,
        audio_saved,
    })
}

/// Whether the audio of the recording is being kept, i.e. speech that was not transcribed can be
/// transcribed later.
async fn recording_audio_is_kept<R: Runtime>(app: &AppHandle<R>) -> bool {
    super::recording_preferences::load_recording_preferences(app)
        .await
        .map(|prefs| prefs.auto_save)
        .unwrap_or(false)
}

/// How long the drain may go without finishing a single chunk before it is treated as hung. One
/// chunk is a whisper call of well under a minute even on a CPU-only machine.
const DRAIN_STALL_LIMIT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Pause the current recording
#[tauri::command]
pub async fn pause_recording<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    info!("Pausing recording");

    // Check if currently recording
    if !IS_RECORDING.load(Ordering::SeqCst) {
        return Err("No recording is currently active".to_string());
    }

    // Access the recording manager and pause it
    let manager_guard = RECORDING_MANAGER.lock().unwrap();
    if let Some(manager) = manager_guard.as_ref() {
        manager.pause_recording().map_err(|e| e.to_string())?;

        // Emit pause event to frontend
        app.emit(
            "recording-paused",
            serde_json::json!({
                "message": "Recording paused"
            }),
        )
        .map_err(|e| e.to_string())?;

        // Update tray menu to reflect paused state
        crate::tray::update_tray_menu(&app);

        info!("Recording paused successfully");
        Ok(())
    } else {
        Err("No recording manager found".to_string())
    }
}

/// Resume the current recording
#[tauri::command]
pub async fn resume_recording<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    info!("Resuming recording");

    // Check if currently recording
    if !IS_RECORDING.load(Ordering::SeqCst) {
        return Err("No recording is currently active".to_string());
    }

    // Access the recording manager and resume it
    let manager_guard = RECORDING_MANAGER.lock().unwrap();
    if let Some(manager) = manager_guard.as_ref() {
        manager.resume_recording().map_err(|e| e.to_string())?;

        // Emit resume event to frontend
        app.emit(
            "recording-resumed",
            serde_json::json!({
                "message": "Recording resumed"
            }),
        )
        .map_err(|e| e.to_string())?;

        // Update tray menu to reflect resumed state
        crate::tray::update_tray_menu(&app);

        info!("Recording resumed successfully");
        Ok(())
    } else {
        Err("No recording manager found".to_string())
    }
}

/// Check if recording is currently paused
#[tauri::command]
pub async fn is_recording_paused() -> bool {
    let manager_guard = RECORDING_MANAGER.lock().unwrap();
    if let Some(manager) = manager_guard.as_ref() {
        manager.is_paused()
    } else {
        false
    }
}

/// Get detailed recording state
#[tauri::command]
pub async fn get_recording_state() -> serde_json::Value {
    let is_recording = IS_RECORDING.load(Ordering::SeqCst);
    let manager_guard = RECORDING_MANAGER.lock().unwrap();

    if let Some(manager) = manager_guard.as_ref() {
        serde_json::json!({
            "is_recording": is_recording,
            "is_paused": manager.is_paused(),
            "is_active": manager.is_active(),
            "recording_duration": manager.get_recording_duration(),
            "active_duration": manager.get_active_recording_duration(),
            "total_pause_duration": manager.get_total_pause_duration(),
            "current_pause_duration": manager.get_current_pause_duration()
        })
    } else {
        serde_json::json!({
            "is_recording": is_recording,
            "is_paused": false,
            "is_active": false,
            "recording_duration": null,
            "active_duration": null,
            "total_pause_duration": 0.0,
            "current_pause_duration": null
        })
    }
}

/// Get the meeting folder path for the current recording
/// Returns the path if a meeting name was set and folder structure initialized
#[tauri::command]
pub async fn get_meeting_folder_path() -> Result<Option<String>, String> {
    let manager_guard = RECORDING_MANAGER.lock().unwrap();
    if let Some(manager) = manager_guard.as_ref() {
        Ok(manager.get_meeting_folder().map(|p| p.to_string_lossy().to_string()))
    } else {
        Ok(None)
    }
}

/// Get accumulated transcript segments from current recording session
/// Used for syncing frontend state after page reload during active recording
#[tauri::command]
pub async fn get_transcript_history() -> Result<Vec<crate::audio::recording_saver::TranscriptSegment>, String> {
    let manager_guard = RECORDING_MANAGER.lock().unwrap();

    if let Some(manager) = manager_guard.as_ref() {
        Ok(manager.get_transcript_segments())
    } else {
        Ok(Vec::new()) // No recording active, return empty
    }
}

/// Get meeting name from current recording session
/// Used for syncing frontend state after page reload during active recording
#[tauri::command]
pub async fn get_recording_meeting_name() -> Result<Option<String>, String> {
    let manager_guard = RECORDING_MANAGER.lock().unwrap();

    if let Some(manager) = manager_guard.as_ref() {
        Ok(manager.get_meeting_name())
    } else {
        Ok(None)
    }
}

// ============================================================================
// CONSENT HOLD ("Nothing is persisted until they agree")
// ============================================================================

/// Arms a hold for the NEXT start of a recording: until the hold is released the
/// mixed audio stays in memory (capped at 10 minutes) and no audio checkpoint or
/// transient sink file is written. `false` disarms. Consumed by the next start
/// whether or not it succeeds.
#[tauri::command]
pub async fn recording_arm_persistence_hold(armed: bool) -> Result<(), String> {
    PERSISTENCE_HOLD_ARMED.store(armed, Ordering::SeqCst);
    Ok(())
}

fn hold_status_json(status: Option<super::persistence_gate::HoldStatus>) -> serde_json::Value {
    let status = status.unwrap_or(super::persistence_gate::HoldStatus {
        held: false,
        state: super::persistence_gate::HoldState::Released,
        buffered_seconds: 0.0,
        cap_seconds: super::persistence_gate::HOLD_CAP_SECONDS,
    });
    serde_json::to_value(status).unwrap_or(serde_json::Value::Null)
}

/// `{ held, state: "held"|"released"|"discarded"|"overflowed", bufferedSeconds, capSeconds }`.
/// A recording without a hold reports `held: false, state: "released"`.
#[tauri::command]
pub async fn recording_persistence_state() -> serde_json::Value {
    let hold = RECORDING_MANAGER.lock().unwrap().as_ref().and_then(|m| m.hold_handle());
    match hold {
        Some(hold) => hold_status_json(Some(hold.status().await)),
        None => hold_status_json(None),
    }
}

/// Consent given: writes what was held (oldest first) and carries on normally.
/// Returns the seconds of audio flushed. A no-op for a recording without a hold.
#[tauri::command]
pub async fn recording_release_persistence_hold() -> Result<f64, String> {
    let (hold, saver) = {
        let guard = RECORDING_MANAGER.lock().unwrap();
        let manager = guard.as_ref().ok_or("No recording in progress")?;
        (manager.hold_handle(), manager.incremental_saver())
    };
    let Some(hold) = hold else { return Ok(0.0) };
    let seconds = hold.status().await.buffered_seconds;
    // Consent given: the broadcast extension may now write call audio.
    super::ios_broadcast::allow_capture(true);
    let flushed = match saver {
        Some(saver) => hold.release_into(&saver).await,
        None => hold.release_into(&tokio::sync::Mutex::new(super::persistence_gate::NoSink)).await,
    };
    if let Some(manager) = RECORDING_MANAGER.lock().unwrap().as_mut() {
        manager.start_pending_transient_writers();
    }
    super::recording_extras::flush(
        RECORDING_MANAGER.lock().unwrap().as_ref().and_then(|m| m.get_meeting_folder()),
    );
    flushed.map_err(|e| format!("Some held audio could not be saved: {e}"))?;
    Ok(seconds)
}

/// The take is thrown away: drops the held audio and transcript text, and drops
/// everything captured from here on. Does not stop the recording - end it with
/// `stop_recording` afterwards, which then saves nothing.
#[tauri::command]
pub async fn recording_discard_held() -> Result<(), String> {
    let hold = {
        let guard = RECORDING_MANAGER.lock().unwrap();
        guard.as_ref().and_then(|m| m.hold_handle())
    };
    if let Some(hold) = hold {
        // The take is thrown away: the extension writes no more call audio.
        super::ios_broadcast::allow_capture(false);
        hold.discard().await;
        super::recording_extras::discard();
        if let Some(manager) = RECORDING_MANAGER.lock().unwrap().as_mut() {
            manager.discard_held_side_data();
        }
    }
    Ok(())
}

// ============================================================================
// MARKERS AND NOTES (journaled the moment they are made)
// ============================================================================

/// The meeting folder to journal into: None while the take is held for consent
/// (nothing may reach disk until they agree) or before the folder exists.
async fn journal_folder() -> Result<Option<std::path::PathBuf>, String> {
    let (folder, hold) = {
        let guard = RECORDING_MANAGER.lock().unwrap();
        let manager = guard.as_ref().ok_or("No recording in progress")?;
        (manager.get_meeting_folder(), manager.hold_handle())
    };
    if let Some(hold) = hold {
        if hold.status().await.held {
            return Ok(None);
        }
    }
    Ok(folder)
}

/// A marker at `t` seconds into the active recording, kept at once.
#[tauri::command]
pub async fn recording_add_marker(t: f64) -> Result<(), String> {
    let folder = journal_folder().await?;
    super::recording_extras::record(folder, |j| j.add_marker(t));
    Ok(())
}

/// A typed note at `t` seconds into the active recording, kept at once.
#[tauri::command]
pub async fn recording_add_note(t: f64, text: String) -> Result<(), String> {
    let folder = journal_folder().await?;
    super::recording_extras::record(folder, |j| j.add_note(t, &text));
    Ok(())
}

// ============================================================================
// DEVICE MONITORING COMMANDS (AirPods/Bluetooth disconnect/reconnect support)
// ============================================================================

/// Get information about the active audio output device
/// Used to warn users about Bluetooth playback issues
#[tauri::command]
pub async fn get_active_audio_output() -> Result<super::playback_monitor::AudioOutputInfo, String> {
    super::playback_monitor::get_active_audio_output()
        .await
        .map_err(|e| format!("Failed to get audio output info: {}", e))
}


// ============================================================================
// MIC HOT-SWAP (disconnect recovery)
// ============================================================================

// Guard against concurrent mic hot-swap tasks. Only used by the disconnect
// fallback path (trigger_mic_fallback_to_default) — the "chase the new
// default" auto-swap has been removed.
static MIC_SWAP_IN_PROGRESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// Bounded retry budget for the disconnect fallback (P1 #2). Counts COMPLETED
// failed attempts; MIC_SWAP_IN_PROGRESS still prevents overlapping swaps.
static MIC_FALLBACK_FAILED_ATTEMPTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const MAX_MIC_FALLBACK_ATTEMPTS: u32 = 3;

/// Perform mic hot-swap using phased locking — never holds RECORDING_MANAGER during I/O
/// except the brief mic-stream stop in Phase 1.
/// If CPAL hangs during stream creation, only this task blocks; stop flow stays unblocked.
async fn perform_mic_hot_swap_task<R: Runtime>(
    new_device_name: String,
    session: &Arc<super::RecordingState>,
    app: AppHandle<R>,
) -> Result<(), String> {
    info!("[HOT_SWAP] Starting mic hot-swap to '{}'", new_device_name);

    match do_mic_swap(&new_device_name, session).await {
        Ok(()) => {
            info!("[HOT_SWAP] Mic switched to '{}'", new_device_name);
            let _ = app.emit("mic-device-switched", serde_json::json!({
                "device_name": new_device_name
            }));
            Ok(())
        }
        Err(e) => {
            if !session_live(session) {
                return Err(e);
            }
            warn!("[HOT_SWAP] First attempt failed: {} — retrying in 500ms", e);
            tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;

            match do_mic_swap(&new_device_name, session).await {
                Ok(()) => {
                    info!("[HOT_SWAP] Mic switched to '{}' on retry", new_device_name);
                    let _ = app.emit("mic-device-switched", serde_json::json!({
                        "device_name": new_device_name
                    }));
                    Ok(())
                }
                Err(e) => {
                    error!("[HOT_SWAP] Mic swap failed after retry: {}", e);
                    if session_live(session) {
                        let _ = app.emit("mic-swap-failed", serde_json::json!({
                            "error": e,
                            "device_name": new_device_name
                        }));
                    }
                    Err(e)
                }
            }
        }
    }
}

/// Phased mic swap — lock is never held during async I/O.
async fn do_mic_swap(device_name: &str, session: &Arc<super::RecordingState>) -> Result<(), String> {
    // Phase 1: Lock briefly — verify identity, take old stream OUT (no teardown under lock)
    let old_mic = {
        let mut guard = RECORDING_MANAGER.lock().unwrap();
        let manager = guard.as_mut().ok_or_else(|| "Recording manager not available".to_string())?;
        if !manager.is_recording() {
            return Err("Recording stopped — aborting mic hot-swap".to_string());
        }
        if !Arc::ptr_eq(manager.get_state(), session) {
            return Err("Session changed before hot-swap — aborting".to_string());
        }
        manager.take_mic_stream_for_swap()
    }; // lock released

    // Tear down the dead mic OUTSIDE the lock — cpal stop()/drop on a
    // disconnected BT device can stall on the CoreAudio HAL lock; doing it
    // under RECORDING_MANAGER would freeze stop_recording (deep-review #2).
    // Non-fatal: the replacement stream is created next regardless, so a
    // teardown error/stall on the already-dead device must not abort the swap.
    if let Some(s) = old_mic {
        if let Err(e) = s.stop() {
            warn!("[HOT_SWAP] Failed to stop old mic stream (proceeding): {}", e);
        }
    }

    // Phase 2: Async I/O WITHOUT lock — may be slow, that's OK
    tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

    // Build the AudioDevice directly from the name — the caller
    // (trigger_mic_fallback_to_default) already resolved it via
    // default_input_device(). Skipping list_audio_devices() here avoids a
    // full cpal enumeration on the exact BT-transition hot path where it's
    // known to hang 100+ s (see H2 in PR-175 review). The real device
    // validation happens inside AudioStream::create → get_device_and_config
    // which does a targeted host.input_devices() lookup by name.
    let device_arc = std::sync::Arc::new(super::AudioDevice::new(
        device_name.to_string(),
        super::DeviceType::Input,
    ));

    info!("[HOT_SWAP] Creating new mic stream for '{}' (lock released)", device_name);
    let new_stream = super::stream::AudioStream::create(
        device_arc.clone(),
        session.clone(),
        super::recording_state::DeviceType::Microphone,
        None,
    ).await.map_err(|e| format!("Failed to create mic stream: {}", e))?;

    // Resolve the current default output OUTSIDE the lock — a CoreAudio stall here
    // must not block stop_recording (which needs RECORDING_MANAGER). (P1 #1)
    let system_name = default_output_device().ok().map(|d| d.name);

    // Phase 3: Lock briefly — install ONLY if still the same session
    {
        let mut guard = RECORDING_MANAGER.lock().unwrap();
        match guard.as_mut() {
            Some(manager) if Arc::ptr_eq(manager.get_state(), session) => {
                manager.set_mic_stream_after_swap(new_stream, device_arc, system_name);
                info!("[HOT_SWAP] Mic hot-swap to '{}' completed", device_name);
            }
            Some(_) => {
                return Err("Session changed during hot-swap — discarding stale mic stream".to_string());
            }
            None => {
                return Err("Recording manager gone during hot-swap".to_string());
            }
        }
    } // lock released

    Ok(())
}

/// Background processor for device monitor events during a recording session.
///
/// The ONLY mid-recording mic switch that is allowed is the fallback from a
/// dead device to the system default, triggered by the device monitor's
/// DeviceDisconnected event. Any other device event is explicitly ignored —
/// recording stays on whatever device was picked at start time until the
/// meeting ends.
///
/// Rationale: auto-swapping to a freshly-connected BT device during recording
/// triggers a reliable hang inside cpal's stream creation on macOS. Locking
/// the device at start eliminates that hang and also makes the recording
/// session predictable.
///
/// The task stops automatically when the receiver is dropped (recording
/// ends / monitor stops).
fn spawn_device_event_processor<R: Runtime>(
    app: AppHandle<R>,
    mut receiver: tokio::sync::mpsc::UnboundedReceiver<DeviceEvent>,
    session: Arc<super::RecordingState>,
) {
    tokio::spawn(async move {
        info!("[DEVICE_EVENTS] Background event processor started");

        while let Some(event) = receiver.recv().await {
            // Skip if recording has stopped
            if !recording_live() {
                info!("[DEVICE_EVENTS] Recording stopped — ignoring event: {:?}", event);
                continue;
            }

            match event {
                DeviceEvent::DeviceDisconnected { ref device_name, ref device_type } => {
                    info!("[DEVICE_EVENTS] Device disconnected: '{}' ({:?})", device_name, device_type);
                    // The only automatic mid-recording mic change allowed:
                    // when the active microphone dies, fall back to the
                    // system default input. Triggered after the device
                    // monitor's polling threshold fires.
                    if matches!(device_type, DeviceMonitorType::Microphone) {
                        let name = device_name.clone();
                        let app_clone = app.clone();
                        let session = session.clone();
                        tokio::spawn(async move {
                            trigger_mic_fallback_to_default(app_clone, name, session).await;
                        });
                    }
                }
                DeviceEvent::DeviceReconnected { ref device_name, ref device_type } => {
                    // Per product decision: once we have fallen back to the
                    // built-in mic we stay there for the rest of the meeting.
                    // This is intentional — just log and do nothing.
                    info!("[DEVICE_EVENTS] Device reconnected: '{}' ({:?}) — staying on current mic (fallback is sticky)", device_name, device_type);
                }
                DeviceEvent::DeviceListChanged => {
                    debug!("[DEVICE_EVENTS] Device list changed");
                }
            }
        }
        info!("[DEVICE_EVENTS] Background event processor stopped (channel closed)");
    });
}

/// Disconnect fallback: swap the active mic to the system default input
/// device. Triggered from the background device event processor after the
/// device monitor's polling threshold (3 × 2s) fires `DeviceDisconnected`
/// for the active microphone.
///
/// `disconnected_name` is the device that just died. We keep it to detect
/// the edge case where macOS hasn't yet updated the system default input
/// away from the dead device — we wait and retry in that case rather than
/// swapping back to the same broken device.
///
/// This function takes the MIC_SWAP_IN_PROGRESS guard itself; the caller
/// must NOT already hold it. If a swap is somehow already running this
/// returns immediately.
async fn trigger_mic_fallback_to_default<R: Runtime>(
    app: AppHandle<R>,
    disconnected_name: String,
    session: Arc<super::RecordingState>,
) {
    if !session_live(&session) {
        info!(
            "[MIC_FALLBACK] Not recording — skipping fallback for '{}'",
            disconnected_name
        );
        return;
    }

    if MIC_FALLBACK_FAILED_ATTEMPTS.load(Ordering::SeqCst) >= MAX_MIC_FALLBACK_ATTEMPTS {
        warn!(
            "[MIC_FALLBACK] {} failed attempts reached — giving up on '{}' (terminal event already announced)",
            MAX_MIC_FALLBACK_ATTEMPTS, disconnected_name
        );
        return;
    }

    if MIC_SWAP_IN_PROGRESS
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        info!(
            "[MIC_FALLBACK] Swap already in progress — skipping fallback for '{}'",
            disconnected_name
        );
        return;
    }

    // Guard that clears MIC_SWAP_IN_PROGRESS on any return path below so a
    // panic or early return can't leave the flag stuck.
    struct SwapGuard;
    impl Drop for SwapGuard {
        fn drop(&mut self) {
            MIC_SWAP_IN_PROGRESS.store(false, Ordering::SeqCst);
        }
    }
    let _guard = SwapGuard;

    info!(
        "[MIC_FALLBACK] Starting fallback from disconnected device '{}'",
        disconnected_name
    );

    // Let macOS finish swapping the system default input away from the dead
    // device. 150ms is enough in practice for the built-in mic to become the
    // default when an explicitly-selected BT device disconnects.
    tokio::time::sleep(tokio::time::Duration::from_millis(150)).await;

    // A Stop-A/Start-B during the sleep swapped our session out. Bail silently —
    // emitting or spending the recovery budget here would fire against B with
    // A's device. Covers the default_input_device() error branch below.
    if !session_live(&session) {
        info!("[MIC_FALLBACK] Session no longer live after wait — aborting fallback for '{}'", disconnected_name);
        return;
    }

    // Query the current system default input. If it still reports the
    // disconnected device, back off once more and re-query — this handles
    // the edge case where the OS hasn't propagated the change yet.
    let fallback_name = match default_input_device() {
        Ok(dev) => dev.name,
        Err(e) => {
            error!("[MIC_FALLBACK] Failed to query default input device: {}", e);
            let _ = app.emit(
                "mic-swap-failed",
                serde_json::json!({
                    "error": format!("Failed to query default input: {}", e),
                    "device_name": disconnected_name,
                }),
            );
            let n = MIC_FALLBACK_FAILED_ATTEMPTS.fetch_add(1, Ordering::SeqCst) + 1;
            if n == MAX_MIC_FALLBACK_ATTEMPTS {
                let _ = app.emit(
                    "mic-recovery-exhausted",
                    serde_json::json!({ "device_name": disconnected_name }),
                );
            }
            return;
        }
    };

    let fallback_name = if fallback_name == disconnected_name {
        warn!(
            "[MIC_FALLBACK] Default input still reports disconnected device '{}' — retrying after 300ms",
            disconnected_name
        );
        tokio::time::sleep(tokio::time::Duration::from_millis(300)).await;
        if !session_live(&session) {
            info!("[MIC_FALLBACK] Session no longer live after retry wait — aborting fallback for '{}'", disconnected_name);
            return;
        }
        match default_input_device() {
            Ok(dev) if dev.name != disconnected_name => dev.name,
            Ok(dev) => {
                error!(
                    "[MIC_FALLBACK] Default input still '{}' after retry — aborting fallback",
                    dev.name
                );
                let _ = app.emit(
                    "mic-swap-failed",
                    serde_json::json!({
                        "error": "System default input still reports disconnected device after retry",
                        "device_name": disconnected_name,
                    }),
                );
                let n = MIC_FALLBACK_FAILED_ATTEMPTS.fetch_add(1, Ordering::SeqCst) + 1;
                if n == MAX_MIC_FALLBACK_ATTEMPTS {
                    let _ = app.emit(
                        "mic-recovery-exhausted",
                        serde_json::json!({ "device_name": disconnected_name }),
                    );
                }
                return;
            }
            Err(e) => {
                error!("[MIC_FALLBACK] Failed to re-query default input device: {}", e);
                let _ = app.emit(
                    "mic-swap-failed",
                    serde_json::json!({
                        "error": format!("Failed to re-query default input: {}", e),
                        "device_name": disconnected_name,
                    }),
                );
                let n = MIC_FALLBACK_FAILED_ATTEMPTS.fetch_add(1, Ordering::SeqCst) + 1;
                if n == MAX_MIC_FALLBACK_ATTEMPTS {
                    let _ = app.emit(
                        "mic-recovery-exhausted",
                        serde_json::json!({ "device_name": disconnected_name }),
                    );
                }
                return;
            }
        }
    } else {
        fallback_name
    };

    info!(
        "[MIC_FALLBACK] Falling back '{}' → '{}'",
        disconnected_name, fallback_name
    );

    // macOS Core Audio pre-wake for the hot-swap path — before we call the
    // rebuild path (which internally calls `AudioDeviceStart` on the new
    // mic), play 150ms of digital silence through the current system
    // output device to force the Core Audio hardware unit out of its idle
    // power state. Without this, `AudioDeviceStart` can return `noErr` but
    // the IO proc will not fire for 10-30 seconds until some other audio
    // nudges the hardware awake — the "backend idle until you play YouTube"
    // symptom from earlier testing.
    //
    // `wake_audio_connection_for_swap` has a built-in fallback: if the
    // current system device name doesn't enumerate (e.g. the BT output just
    // disappeared), it plays through `default_output_device()` instead,
    // which on macOS will now be the built-in speakers — exactly the
    // hardware unit we want to wake for the fallback mic.
    //
    // Non-fatal: on error we log and proceed to the swap anyway. A failed
    // wake is strictly better than no wake.
    #[cfg(target_os = "macos")]
    {
        // Read from the captured session directly (no manager lock) — this
        // stays correct even if the global manager has since been swapped by
        // a Stop/Start of a different session.
        let sys_device_name = session.get_system_device().map(|d| d.name.clone());
        if let Some(name) = sys_device_name {
            match super::recording_manager::wake_audio_connection_for_swap(&name).await {
                Ok(()) => info!("[MIC_FALLBACK] Pre-swap audio wake completed"),
                Err(e) => warn!(
                    "[MIC_FALLBACK] Pre-swap audio wake failed: {} — proceeding anyway",
                    e
                ),
            }
        } else {
            log::debug!("[MIC_FALLBACK] No system device recorded — skipping pre-swap wake");
        }
    }

    // Stop may have started during the sleeps above — bail before touching
    // the (possibly already taken) manager.
    if !session_live(&session) {
        info!("[MIC_FALLBACK] Recording stopping — aborting fallback for '{}'", disconnected_name);
        return;
    }

    // perform_mic_hot_swap_task performs its own retry-once logic on failure
    // and emits the mic-device-switched / mic-swap-failed events, so we can
    // just delegate here. It does NOT touch MIC_SWAP_IN_PROGRESS internally.
    match perform_mic_hot_swap_task(fallback_name.clone(), &session, app.clone()).await {
        Ok(()) => {
            info!(
                "[MIC_FALLBACK] Fallback complete: now recording via '{}'",
                fallback_name
            );
            MIC_FALLBACK_FAILED_ATTEMPTS.store(0, Ordering::SeqCst);
        }
        Err(e) => {
            error!("[MIC_FALLBACK] Fallback swap failed: {}", e);
            if !session_live(&session) {
                return;
            }
            let n = MIC_FALLBACK_FAILED_ATTEMPTS.fetch_add(1, Ordering::SeqCst) + 1;
            if n == MAX_MIC_FALLBACK_ATTEMPTS {
                let _ = app.emit(
                    "mic-recovery-exhausted",
                    serde_json::json!({ "device_name": disconnected_name }),
                );
            }
        }
    }
}

#[cfg(test)]
mod start_failure_notifier_tests {
    use super::StartFailureNotifier;
    use std::cell::Cell;

    #[test]
    fn notifies_when_the_start_attempt_exits_early() {
        let notified = Cell::new(0);
        fn fails_midway(notified: &Cell<u32>) -> Result<(), String> {
            let _notifier = StartFailureNotifier::new(|| notified.set(notified.get() + 1));
            Err::<(), String>("mic verification failed".into())?;
            Ok(())
        }
        assert!(fails_midway(&notified).is_err());
        assert_eq!(notified.get(), 1);
    }

    #[test]
    fn stays_silent_once_the_recording_is_live() {
        let notified = Cell::new(0);
        {
            let notifier = StartFailureNotifier::new(|| notified.set(notified.get() + 1));
            notifier.disarm();
        }
        assert_eq!(notified.get(), 0);
    }
}

#[cfg(test)]
mod stop_tail_tests {
    use super::{record_transcript_update, IS_RECORDING_STOPPING, RECORDING_MANAGER, STOP_TAIL_SEGMENTS};
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;

    // These tests share process-wide statics, so they take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn update_json(sequence_id: u64, text: &str) -> String {
        serde_json::json!({
            "text": text,
            "timestamp": "14:30:05",
            "source": "mic",
            "sequence_id": sequence_id,
            "chunk_start_time": 0.0,
            "is_partial": false,
            "confidence": 0.9,
            "audio_start_time": 1.0,
            "audio_end_time": 2.5,
            "duration": 1.5
        })
        .to_string()
    }

    fn reset() {
        IS_RECORDING_STOPPING.store(false, Ordering::SeqCst);
        STOP_TAIL_SEGMENTS.lock().unwrap().clear();
        *RECORDING_MANAGER.lock().unwrap() = None;
    }

    #[test]
    fn parks_segments_that_arrive_while_a_stop_is_draining() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        IS_RECORDING_STOPPING.store(true, Ordering::SeqCst);

        record_transcript_update(&update_json(3, "the last chunk"));

        let parked = STOP_TAIL_SEGMENTS.lock().unwrap().clone();
        reset();
        assert_eq!(parked.len(), 1);
        assert_eq!(parked[0].sequence_id, 3);
        assert_eq!(parked[0].text, "the last chunk");
        assert_eq!(parked[0].id, "seg_3");
    }

    #[test]
    fn ignores_segments_when_nothing_is_recording_or_stopping() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset();

        record_transcript_update(&update_json(1, "stray"));

        let parked = STOP_TAIL_SEGMENTS.lock().unwrap().len();
        reset();
        assert_eq!(parked, 0);
    }

    #[test]
    fn ignores_a_payload_that_is_not_a_transcript_update() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        IS_RECORDING_STOPPING.store(true, Ordering::SeqCst);

        record_transcript_update("not json");
        record_transcript_update("{\"text\": \"missing the other fields\"}");

        let parked = STOP_TAIL_SEGMENTS.lock().unwrap().len();
        reset();
        assert_eq!(parked, 0);
    }
}

/// True while a recording is open and not being stopped (the sleep guard asks).
pub fn recording_is_live() -> bool {
    recording_live()
}
