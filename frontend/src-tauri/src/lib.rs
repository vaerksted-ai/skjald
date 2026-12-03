use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex as StdMutex;
// Removed unused import

// Performance optimization: Conditional logging macros for hot paths
#[cfg(debug_assertions)]
macro_rules! perf_debug {
    ($($arg:tt)*) => {
        log::debug!($($arg)*)
    };
}

#[cfg(not(debug_assertions))]
macro_rules! perf_debug {
    ($($arg:tt)*) => {};
}

#[cfg(debug_assertions)]
macro_rules! perf_trace {
    ($($arg:tt)*) => {
        log::trace!($($arg)*)
    };
}

#[cfg(not(debug_assertions))]
macro_rules! perf_trace {
    ($($arg:tt)*) => {};
}

// Make these macros available to other modules
pub(crate) use perf_debug;
pub(crate) use perf_trace;

// Re-export async logging macros for external use (removed due to macro conflicts)

// Declare audio module
pub mod analytics;
pub mod api;
pub mod app_preferences;
pub mod audio;
pub mod calendar;
pub mod calendar_reminder;
pub mod cloud_account;
pub mod cloud_client;
pub mod cloud_outcomes;
pub mod cloud_processing;
pub mod cloud_run;
pub mod config;
pub mod console_utils;
pub mod database;
pub mod dictation;
pub mod dictionary;
pub mod meeting_detector;
pub mod foreground;
pub mod notifications;
pub mod data_protection;
pub mod privacy;
pub mod voice_privacy;
pub mod recording_health;
pub mod recording_session;
pub mod sleep_guard;
pub mod own_voice;
pub mod cloud_upload_ios;
pub mod cloud_apple_ios;
pub mod cloud_push_ios;
pub mod storekit;
pub mod eventkit;
pub mod import_inbox;
#[cfg(target_os = "macos")]
pub mod eventkit_mac;
pub mod watch_capture;
pub mod record_flow;
pub mod consent;
pub mod retention;
pub mod app_menu;
pub mod export;
pub mod ollama;
pub mod onboarding;
pub mod openai;
pub mod anthropic;
pub mod groq;
pub mod openrouter;
pub mod local_api;
pub use skjald_core::meeting_markdown;
pub mod parakeet_engine;
pub mod hviske_engine;
pub mod hviske_download;
pub mod state;
pub mod summary;
#[cfg(test)]
pub mod test_support;
pub mod transcript_language_preferences;
pub mod tray;
pub mod utils;
pub mod webhooks;
pub mod whisper_engine;

use audio::{list_audio_devices, AudioDevice, trigger_audio_permission};
use log::{error as log_error, info as log_info};
use notifications::commands::NotificationManagerState;
use std::sync::Arc;
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::RwLock;

static RECORDING_FLAG: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "windows")]
static ONNX_RUNTIME_INIT_ERROR: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub(crate) fn ensure_onnx_runtime_available() -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    if let Some(error) = ONNX_RUNTIME_INIT_ERROR.get() {
        anyhow::bail!("{error}");
    }

    Ok(())
}

#[cfg(target_os = "windows")]
fn catch_onnx_runtime_init<F, E>(init: F) -> Result<(), String>
where
    F: FnOnce() -> Result<(), E>,
    E: std::fmt::Display,
{
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(init)) {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("unknown panic");
            Err(format!("ONNX Runtime initialization panicked: {message}"))
        }
    }
}

#[cfg(target_os = "windows")]
fn record_onnx_runtime_failure(error: String) {
    log::error!("{error}");
    // The Parakeet model (now in skjald-core) checks the core's copy before it loads.
    skjald_core::engines::record_onnx_runtime_failure(error.clone());
    let _ = ONNX_RUNTIME_INIT_ERROR.set(error);
}

#[cfg(all(test, target_os = "windows"))]
mod onnx_runtime_tests {
    use super::catch_onnx_runtime_init;

    #[test]
    fn catch_onnx_runtime_init_converts_errors_and_panics() {
        assert!(catch_onnx_runtime_init(|| Ok::<(), &str>(())).is_ok());
        assert_eq!(
            catch_onnx_runtime_init(|| Err::<(), _>("initializer error")),
            Err("initializer error".to_string())
        );

        let error = catch_onnx_runtime_init(|| -> Result<(), &str> {
            panic!("synthetic loader panic");
        })
        .unwrap_err();
        assert!(error.contains("synthetic loader panic"));
    }
}

// Global language preference storage (default to "auto-translate" for automatic translation to English)
static LANGUAGE_PREFERENCE: std::sync::LazyLock<StdMutex<String>> =
    std::sync::LazyLock::new(|| StdMutex::new("auto-translate".to_string()));

#[derive(Debug, Deserialize)]
struct RecordingArgs {
    save_path: String,
}

#[derive(Debug, Serialize, Clone)]
struct TranscriptionStatus {
    chunks_in_queue: usize,
    is_processing: bool,
    last_activity_ms: u64,
}

#[tauri::command]
async fn start_recording<R: Runtime>(
    app: AppHandle<R>,
    mic_device_name: Option<String>,
    system_device_name: Option<String>,
    meeting_name: Option<String>,
) -> Result<(), String> {
    log_info!("🔥 CALLED start_recording with meeting: {:?}", meeting_name);
    log_info!(
        "📋 Backend received parameters - mic: {:?}, system: {:?}, meeting: {:?}",
        mic_device_name,
        system_device_name,
        meeting_name
    );

    if is_recording().await {
        return Err("Recording already in progress".to_string());
    }

    // Call the actual audio recording system with meeting name
    match audio::recording_commands::start_recording_with_devices_and_meeting(
        app.clone(),
        mic_device_name,
        system_device_name,
        meeting_name.clone(),
    )
    .await
    {
        Ok(_) => {
            RECORDING_FLAG.store(true, Ordering::SeqCst);
            tray::update_tray_menu(&app);

            log_info!("Recording started successfully");

            Ok(())
        }
        Err(e) => {
            log_error!("Failed to start audio recording: {}", e);
            Err(format!("Failed to start recording: {}", e))
        }
    }
}

#[tauri::command]
async fn stop_recording<R: Runtime>(app: AppHandle<R>, args: RecordingArgs) -> Result<(), String> {
    log_info!("Attempting to stop recording...");

    // Check the actual audio recording system state instead of the flag
    if !audio::recording_commands::is_recording().await {
        log_info!("Recording is already stopped");
        return Ok(());
    }

    // Call the actual audio recording system to stop
    match audio::recording_commands::stop_recording(
        app.clone(),
        audio::recording_commands::RecordingArgs {
            save_path: args.save_path.clone(),
        },
    )
    .await
    {
        Ok(_) => {
            RECORDING_FLAG.store(false, Ordering::SeqCst);
            tray::update_tray_menu(&app);

            // Create the save directory if it doesn't exist
            if let Some(parent) = std::path::Path::new(&args.save_path).parent() {
                if !parent.exists() {
                    log_info!("Creating directory: {:?}", parent);
                    if let Err(e) = std::fs::create_dir_all(parent) {
                        let err_msg = format!("Failed to create save directory: {}", e);
                        log_error!("{}", err_msg);
                        return Err(err_msg);
                    }
                }
            }

            Ok(())
        }
        Err(e) => {
            log_error!("Failed to stop audio recording: {}", e);
            // Still update the flag even if stopping failed
            RECORDING_FLAG.store(false, Ordering::SeqCst);
            tray::update_tray_menu(&app);
            Err(format!("Failed to stop recording: {}", e))
        }
    }
}

#[tauri::command]
async fn is_recording() -> bool {
    audio::recording_commands::is_recording().await
}

#[tauri::command]
fn get_transcription_status() -> TranscriptionStatus {
    TranscriptionStatus {
        chunks_in_queue: 0,
        is_processing: false,
        last_activity_ms: 0,
    }
}

#[tauri::command]
fn read_audio_file(file_path: String) -> Result<Vec<u8>, String> {
    match std::fs::read(&file_path) {
        Ok(data) => Ok(data),
        Err(e) => Err(format!("Failed to read audio file: {}", e)),
    }
}

#[tauri::command]
async fn save_transcript(file_path: String, content: String) -> Result<(), String> {
    log_info!("Saving transcript to: {}", file_path);

    // Ensure parent directory exists
    if let Some(parent) = std::path::Path::new(&file_path).parent() {
        if !parent.exists() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create directory: {}", e))?;
        }
    }

    // Write content to file
    std::fs::write(&file_path, content)
        .map_err(|e| format!("Failed to write transcript: {}", e))?;

    log_info!("Transcript saved successfully");
    Ok(())
}

// Audio level monitoring commands
#[tauri::command]
async fn start_audio_level_monitoring<R: Runtime>(
    app: AppHandle<R>,
    device_names: Vec<String>,
) -> Result<(), String> {
    log_info!(
        "Starting audio level monitoring for devices: {:?}",
        device_names
    );

    audio::simple_level_monitor::start_monitoring(app, device_names)
        .await
        .map_err(|e| format!("Failed to start audio level monitoring: {}", e))
}

#[tauri::command]
async fn stop_audio_level_monitoring() -> Result<(), String> {
    log_info!("Stopping audio level monitoring");

    audio::simple_level_monitor::stop_monitoring()
        .await
        .map_err(|e| format!("Failed to stop audio level monitoring: {}", e))
}

#[tauri::command]
async fn is_audio_level_monitoring() -> bool {
    audio::simple_level_monitor::is_monitoring()
}

// Analytics commands are now handled by analytics::commands module

// Whisper commands are now handled by whisper_engine::commands module

#[tauri::command]
async fn get_audio_devices() -> Result<Vec<AudioDevice>, String> {
    list_audio_devices()
        .await
        .map_err(|e| format!("Failed to list audio devices: {}", e))
}

async fn start_notification_system_inner(app: &AppHandle<tauri::Wry>) {
    log::info!("Initializing notification system...");
    let notif_state = app.state::<NotificationManagerState<tauri::Wry>>();
    if notif_state.read().await.is_some() {
        return;
    }
    match notifications::commands::initialize_notification_manager(app.clone()).await {
        Ok(manager) => {
            if let Err(e) = manager.set_consent(true).await {
                log::error!("Failed to set initial consent: {}", e);
            }
            if let Err(e) = manager.request_permission().await {
                log::error!("Failed to request initial permission: {}", e);
            }
            let mut state_lock = notif_state.write().await;
            *state_lock = Some(manager);
            log::info!("Notification system initialized with default permissions");
        }
        Err(e) => log::error!("Failed to initialize notification manager: {}", e),
    }
}

/// Called by the frontend when first-run onboarding finishes.
#[tauri::command]
async fn start_notification_system(app: AppHandle<tauri::Wry>) -> Result<(), String> {
    start_notification_system_inner(&app).await;
    Ok(())
}

#[tauri::command]
async fn trigger_microphone_permission() -> Result<bool, String> {
    trigger_audio_permission()
        .map_err(|e| format!("Failed to trigger microphone permission: {}", e))
}

/// The microphone permission as the system holds it, without asking: `authorized`, `denied`
/// (refused or restricted) or `not_determined`. Windows and Linux have no such gate, so they
/// answer `authorized`.
#[tauri::command]
fn get_microphone_permission() -> String {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        use cidre::av;
        return match av::CaptureDevice::authorization_status_for_media_type(av::MediaType::audio()) {
            Ok(av::AuthorizationStatus::Authorized) => "authorized",
            Ok(av::AuthorizationStatus::NotDetermined) => "not_determined",
            _ => "denied",
        }
        .to_string();
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    "authorized".to_string()
}

#[tauri::command]
async fn start_recording_with_devices<R: Runtime>(
    app: AppHandle<R>,
    mic_device_name: Option<String>,
    system_device_name: Option<String>,
) -> Result<(), String> {
    start_recording_with_devices_and_meeting(app, mic_device_name, system_device_name, None).await
}

#[tauri::command]
async fn start_recording_with_devices_and_meeting<R: Runtime>(
    app: AppHandle<R>,
    mic_device_name: Option<String>,
    system_device_name: Option<String>,
    meeting_name: Option<String>,
) -> Result<(), String> {
    log_info!("🚀 CALLED start_recording_with_devices_and_meeting - Mic: {:?}, System: {:?}, Meeting: {:?}",
             mic_device_name, system_device_name, meeting_name);

    // Call the recording module functions that support meeting names
    let recording_result = match (mic_device_name.clone(), system_device_name.clone()) {
        (None, None) => {
            log_info!(
                "No devices specified, starting with defaults and meeting: {:?}",
                meeting_name
            );
            audio::recording_commands::start_recording_with_meeting_name(app.clone(), meeting_name)
                .await
        }
        _ => {
            log_info!(
                "Starting with specified devices: mic={:?}, system={:?}, meeting={:?}",
                mic_device_name,
                system_device_name,
                meeting_name
            );
            audio::recording_commands::start_recording_with_devices_and_meeting(
                app.clone(),
                mic_device_name,
                system_device_name,
                meeting_name,
            )
            .await
        }
    };

    match recording_result {
        Ok(_) => {
            log_info!("Recording started successfully via tauri command");
            Ok(())
        }
        Err(e) => {
            log_error!("Failed to start recording via tauri command: {}", e);
            Err(e)
        }
    }
}

#[tauri::command]
async fn set_language_preference(language: String) -> Result<(), String> {
    let mut lang_pref = LANGUAGE_PREFERENCE
        .lock()
        .map_err(|e| format!("Failed to set language preference: {}", e))?;
    log_info!("Setting language preference to: {}", language);
    *lang_pref = language;
    Ok(())
}

// Internal helper function to get language preference (for use within Rust code)
pub fn get_language_preference_internal() -> Option<String> {
    LANGUAGE_PREFERENCE.lock().ok().map(|lang| lang.clone())
}

// On desktop this is called from main.rs. iOS has no Rust `main`: Xcode compiles
// gen/apple/Sources/skjald/main.mm, whose `main()` calls `start_app()` across the FFI
// boundary (declared in that directory's bindings.h). `mobile_entry_point` is what emits
// that `extern "C" fn start_app` symbol; without it the app target fails to link with
// `Undefined symbols: _start_app, referenced from _main in main.o`. The `mobile` cfg is
// set by tauri_build::build() in build.rs, so desktop builds are unaffected.
/// The log plugin for a `RUST_LOG` value (`info`, `debug`, `info,ort=warn`, `app_lib::cloud_client=debug`): a bare level
/// sets the default, `target=level` sets one module. Unknown words are ignored, and an empty value is info.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn file_logger<R: tauri::Runtime>(spec: &str) -> tauri::plugin::TauriPlugin<R> {
    use std::str::FromStr;
    use tauri_plugin_log::{RotationStrategy, Target, TargetKind};
    let mut builder = tauri_plugin_log::Builder::new()
        .clear_targets()
        .targets([
            Target::new(TargetKind::Stdout),
            Target::new(TargetKind::LogDir { file_name: Some("skjald".into()) }),
        ])
        // About 5 MB a file, five files: a long session or a debug run cannot fill the disk.
        .max_file_size(5_000_000)
        .rotation_strategy(RotationStrategy::KeepSome(5))
        .level(log::LevelFilter::Info);
    for directive in spec.split(',').map(str::trim).filter(|d| !d.is_empty()) {
        match directive.split_once('=') {
            Some((target, level)) => {
                if let Ok(level) = log::LevelFilter::from_str(level.trim()) {
                    builder = builder.level_for(target.trim().to_string(), level);
                }
            }
            None => {
                if let Ok(level) = log::LevelFilter::from_str(directive) {
                    builder = builder.level(level);
                }
            }
        }
    }
    builder.build()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default();

    // The only logger: the terminal (when there is one) and a file in `~/Library/Logs/<bundle id>/` (macOS),
    // `%LOCALAPPDATA%\<bundle id>\logs` (Windows) or `~/.local/share/<bundle id>/logs` (Linux). A packaged app has no
    // terminal, so without the file a failure leaves nothing behind. `RUST_LOG` still sets the level.
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    {
        builder = builder.plugin(file_logger(&std::env::var("RUST_LOG").unwrap_or_default()));
    }

    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            log_info!(
                "Second app instance requested with args: {:?}, cwd: {:?}",
                args,
                cwd
            );

            tray::focus_main_window(app);
        }));
    }

    // Global hotkeys, launch-at-login, and self-updating outside App Store review are all
    // desktop-only concepts with no iOS equivalent (sandboxing forbids global shortcuts and
    // autostart; App Store policy forbids self-updating).
    #[cfg(not(target_os = "ios"))]
    {
        builder = builder
            .plugin(tauri_plugin_updater::Builder::new().build())
            .plugin(tauri_plugin_global_shortcut::Builder::new().build())
            .plugin(tauri_plugin_autostart::init(
                tauri_plugin_autostart::MacosLauncher::LaunchAgent,
                None,
            ));
    }

    // In-house plugin backing open_external_url and the calendar OAuth flows on iOS
    // (see calendar/commands.rs and api/api.rs) - see plugins/tauri-plugin-web-auth.
    #[cfg(target_os = "ios")]
    {
        builder = builder.plugin(tauri_plugin_web_auth::init());
        // Call interruptions and the recording Live Activity - see recording_session.rs.
        builder = builder.plugin(tauri_plugin_recording_session::init());
        // The Skjald Cloud subscription (In-App Purchase) - see storekit.rs.
        builder = builder.plugin(tauri_plugin_storekit::init());
        // Recordings from the Apple Watch app - see watch_capture.rs.
        builder = builder.plugin(tauri_plugin_watch_capture::init());
        // The calendars on the device, read-only - see eventkit.rs.
        builder = builder.plugin(tauri_plugin_eventkit::init());
    }

    builder
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .manage(whisper_engine::parallel_commands::ParallelProcessorState::new())
        .manage(Arc::new(RwLock::new(
            None::<notifications::manager::NotificationManager<tauri::Wry>>,
        )) as NotificationManagerState<tauri::Wry>)
        .manage(audio::init_system_audio_state())
        .manage(summary::summary_engine::ModelManagerState(Arc::new(tokio::sync::Mutex::new(None))))
        .manage(meeting_detector::new_state())
        .manage(local_api::state::LocalApiRuntimeState::default())
        .manage(calendar::state::CalendarOAuthState::default())
        .manage(calendar::microsoft_state::MicrosoftCalendarOAuthState::default())
        .setup(|_app| {
            #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
            sleep_guard::start(_app.handle().clone());
            // Files sent to the app and never imported (a crash, a sheet dismissed in the dark).
            import_inbox::sweep(_app.handle());
            #[cfg(target_os = "windows")]
            match _app.path().resolve(
                "onnxruntime.dll",
                tauri::path::BaseDirectory::Resource,
            ) {
                Ok(runtime_path) => {
                    match catch_onnx_runtime_init(|| {
                        ort::init_from(runtime_path.to_string_lossy().into_owned())
                            .with_telemetry(false)
                            .commit()
                            .map(|_| ())
                    }) {
                        Ok(()) => log::info!(
                            "Initialized bundled ONNX Runtime from {}",
                            runtime_path.display()
                        ),
                        Err(error) => record_onnx_runtime_failure(format!(
                            "Failed to initialize bundled ONNX Runtime from {}: {}",
                            runtime_path.display(),
                            error
                        )),
                    }
                }
                Err(error) => record_onnx_runtime_failure(format!(
                    "Failed to resolve bundled ONNX Runtime resource: {}",
                    error
                )),
            };

            log::info!("Application setup complete");

            // iOS: other apps' audio (ReplayKit broadcast extension), when this build has it.
            #[cfg(target_os = "ios")]
            audio::ios_broadcast::init(_app.handle());
            // iOS: relay call interruptions and Live Activity Stop taps to the webview.
            recording_session::start_event_relay(_app.handle());
            // iOS: the background URLSession uploader needs the app handle (cloud_upload_ios.rs).
            #[cfg(target_os = "ios")]
            {
                cloud_upload_ios::init(_app.handle().clone());
                // The core's cloud client uploads through it, polls through it and asks it for the push token.
                cloud_upload_ios::seam::register_seams();
            }
            // Skjald Cloud: the app's version for `X-Skjald-Client` (the service answers 426 to an
            // old one), the webhook hook and the language preference for jobs.
            skjald_core::cloud::seams::set_client_version(env!("CARGO_PKG_VERSION"));
            record_flow::cloud_process::install();
            // Skjald Cloud jobs the service still holds from the last run (a locked phone, a closed app):
            // settled once the database is up and the startup sweeps above have had their turn.
            {
                let cloud_app = _app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                    record_flow::cloud_process::resume_pending(&cloud_app).await;
                });
            }
            // iOS: Data Protection class on what is stored (and verified, for the processing record).
            data_protection::start(_app.handle());
            // iOS: outcomes are written in-process (no sidecar).
            recording_session::register_in_process_generator(_app.handle());
            // iOS: relay StoreKit entitlement changes to the webview.
            storekit::start_event_relay(_app.handle());
            // iOS: import recordings the Apple Watch sends.
            watch_capture::start_event_relay(_app.handle());
            // Keep & delete: apply the retention schedule now and once a day.
            retention::start_daily_sweep(_app.handle());
            // macOS: the standard menu, minus Minimize's ⌘M (the app's Mark shortcut).
            if let Err(e) = app_menu::install(_app.handle()) {
                log::error!("Failed to install the application menu: {}", e);
            }

            // Initialize system tray
            if let Err(e) = tray::create_tray(_app.handle()) {
                log::error!("Failed to create system tray: {}", e);
            }

            // Notifications are initialised (and their permission asked) only once onboarding is
            // done, so the OS prompt never lands before the page that explains it. A first run
            // calls `start_notification_system` from the frontend when onboarding completes.
            let app_for_notif = _app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let completed = onboarding::load_onboarding_status(&app_for_notif)
                    .await
                    .map(|s| s.completed)
                    .unwrap_or(false);
                if completed {
                    start_notification_system_inner(&app_for_notif).await;
                } else {
                    log::info!("Onboarding not complete; notification setup deferred");
                }
            });

            // Set models directory to use app_data_dir (unified storage location)
            whisper_engine::commands::set_models_directory(&_app.handle());

            // Phase 3: clear any stale mic/system-only transient diarization audio left
            // behind by a crash or forced shutdown during a previous session.
            if let Ok(app_data_dir) = _app.path().app_data_dir() {
                audio::transient_sink::sweep_stale_transient_files(&app_data_dir);
            }

            // Initialize Whisper engine on startup
            tauri::async_runtime::spawn(async {
                if let Err(e) = whisper_engine::commands::whisper_init().await {
                    log::error!("Failed to initialize Whisper engine on startup: {}", e);
                }
            });

            // Set Parakeet models directory
            parakeet_engine::commands::set_models_directory(&_app.handle());

            // Initialize Parakeet engine on startup
            tauri::async_runtime::spawn(async {
                if let Err(e) = parakeet_engine::commands::parakeet_init().await {
                    log::error!("Failed to initialize Parakeet engine on startup: {}", e);
                }
            });

            // Initialize ModelManager for summary engine (async, non-blocking)
            let app_handle_for_model_manager = _app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match summary::summary_engine::commands::init_model_manager_at_startup(&app_handle_for_model_manager).await {
                    Ok(_) => log::info!("ModelManager initialized successfully at startup"),
                    Err(e) => {
                        log::warn!("Failed to initialize ModelManager at startup: {}", e);
                        log::warn!("ModelManager will be lazy-initialized on first use");
                    }
                }
            });

            // Proactively download diarization models on startup (idempotent, cheap no-op
            // once already present) so the multi-minute first-run download isn't sitting
            // on a real meeting's critical path. Redundantly retried at recording-start too.
            let app_handle_for_diarization_prefetch = _app.handle().clone();
            tauri::async_runtime::spawn(async move {
                audio::diarization::prefetch_diarization_models(&app_handle_for_diarization_prefetch).await;
            });

            // Trigger system audio permission request on startup (similar to microphone permission)
            // #[cfg(target_os = "macos")]
            // {
            //     tauri::async_runtime::spawn(async {
            //         if let Err(e) = audio::permissions::trigger_system_audio_permission() {
            //             log::warn!("Failed to trigger system audio permission: {}", e);
            //         }
            //     });
            // }

            // Initialize database (handles first launch detection and conditional setup)
            tauri::async_runtime::block_on(async {
                database::setup::initialize_database_on_startup(&_app.handle()).await
            })
            .expect("Failed to initialize database");

            // Resume any webhook deliveries left pending from a previous session
            // (crash-safe retry resume). No-op on first launch, where AppState
            // isn't managed yet until onboarding completes.
            if let Some(app_state) = _app.try_state::<state::AppState>() {
                webhooks::commands::spawn_startup_resume(app_state.db_manager.pool().clone());
            }

            // A summary attempt still PENDING now belongs to a job that died with the previous run.
            // Fail it here, before the UI can open the meeting and start polling a dead job. Runs
            // to completion (one UPDATE) so it is settled before the first window loads.
            // The ones started in the last day are written again once diarization has had its turn
            // (below); the app being closed mid-write is not the person's doing.
            let mut resume_outcomes: Vec<String> = Vec::new();
            if let Some(app_state) = _app.try_state::<state::AppState>() {
                let pool = app_state.db_manager.pool().clone();
                match tauri::async_runtime::block_on(
                    database::repositories::summary::SummaryProcessesRepository::interrupted_recent_meeting_ids(
                        &pool,
                        chrono::Duration::hours(24),
                    ),
                ) {
                    Ok(ids) => resume_outcomes = ids,
                    Err(e) => log::error!("Failed to list interrupted summary attempts: {}", e),
                }
                match tauri::async_runtime::block_on(
                    database::repositories::summary::SummaryProcessesRepository::fail_interrupted_attempts(&pool),
                ) {
                    Ok(0) => {}
                    Ok(count) => log::info!("Marked {} interrupted summary attempt(s) as failed on startup", count),
                    Err(e) => log::error!("Failed to reconcile interrupted summary attempts: {}", e),
                }
            }

            // Reconcile any meeting left at diarization_status = running by a
            // crash or forced quit mid-diarization, so the column can never be stuck
            // forever -- mirrors the transient-file sweep above. Since the
            // transcription.completed webhook now fires from diarization's own
            // terminal-state transition rather than at save time, a meeting
            // reconciled here would otherwise never get its webhook at all --
            // so dispatch it now, for each affected meeting.
            if let Some(app_state) = _app.try_state::<state::AppState>() {
                let pool = app_state.db_manager.pool().clone();
                let resume_app = _app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    // Unnamed voices keep a sample only for a while (and not past their meeting):
                    // sweep at launch, not only when a later meeting happens to be diarized.
                    if let Err(e) = database::repositories::speaker_embeddings::SpeakerEmbeddingsRepository::purge_unnamed(
                        &pool,
                        chrono::Duration::days(skjald_core::engines::diarization::UNNAMED_SAMPLE_DAYS),
                    )
                    .await
                    {
                        log::warn!("Could not purge unnamed voice samples at launch: {}", e);
                    }
                    match audio::diarization::reconcile_stale_diarization_on_startup(&pool).await {
                        Ok(meeting_ids) if meeting_ids.is_empty() => {}
                        Ok(meeting_ids) => {
                            log::info!(
                                "Reconciled {} meeting(s) with stale diarization_status on startup",
                                meeting_ids.len()
                            );
                            for meeting_id in meeting_ids {
                                // Cut off by the app closing: run it again. A resumed job sends its own
                                // webhook when it ends; only one that cannot start is reported failed.
                                if audio::diarization::resume_after_restart(&resume_app, &meeting_id).await {
                                    log::info!("Resumed diarization for {}", meeting_id);
                                    continue;
                                }
                                webhooks::dispatcher::dispatch_transcription_completed_webhook(
                                    &pool,
                                    &meeting_id,
                                    "failed",
                                )
                                .await;
                            }
                        }
                        Err(e) => log::error!("Failed to sweep stale diarization_status: {}", e),
                    }

                    // Then the outcomes that were being written, one at a time (the model is heavy).
                    for meeting_id in resume_outcomes {
                        while audio::diarization::is_diarization_in_progress() {
                            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        }
                        let state = resume_app.state::<state::AppState>();
                        log::info!("Writing the outcome again for {} (interrupted by the app closing)", meeting_id);
                        if let Err(e) =
                            api::session_commands::api_write_outcome(resume_app.clone(), state, meeting_id.clone(), None).await
                        {
                            log::warn!("Could not resume the outcome for {}: {}", meeting_id, e);
                        }
                    }
                });
            }

            // Resume the local API server if it was left enabled from a previous
            // session. No-op on first launch, before AppState is managed.
            let app_handle_for_local_api = _app.handle().clone();
            tauri::async_runtime::spawn(async move {
                local_api::commands::maybe_autostart(&app_handle_for_local_api).await;
            });

            // Initialize bundled templates directory for dynamic template discovery
            log::info!("Initializing bundled templates directory...");
            if let Ok(resource_path) = _app.handle().path().resource_dir() {
                let templates_dir = resource_path.join("templates");
                log::info!("Setting bundled templates directory to: {:?}", templates_dir);
                summary::templates::set_bundled_templates_dir(templates_dir);
            } else {
                log::warn!("Failed to resolve resource directory for templates");
            }

            // Create the dictation HUD window and register the push-to-talk shortcut.
            // Dictation (global hotkey + HUD + simulated paste into other apps) is a
            // desktop-only feature - no equivalent on iOS's sandboxed, single-foreground-app
            // model.
            #[cfg(not(target_os = "ios"))]
            dictation::init(&_app.handle());

            // Apply startup-time effects for general app preferences (HUD idle visibility,
            // Dock/Taskbar visibility) - `launch_at_startup` is applied by the frontend via
            // the autostart plugin's JS API instead, since that's where the real OS state lives.
            let app_prefs = app_preferences::load_app_preferences(&_app.handle());
            #[cfg(not(target_os = "ios"))]
            if app_prefs.always_show_hud {
                dictation::hud::show_idle(&_app.handle());
            }
            app_preferences::apply_show_in_dock(&_app.handle(), app_prefs.show_in_dock);
            app_preferences::apply_saved_theme(&_app.handle());
            // Background window-polling meeting detection has no iOS equivalent (no
            // background access to other apps' windows in the sandbox).
            #[cfg(not(target_os = "ios"))]
            if app_prefs.auto_detect_meetings {
                let app_for_meeting_detector = _app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    meeting_detector::start(&app_for_meeting_detector).await;
                });
            }

            // Calendar-time-triggered meeting reminders: a second, window-independent
            // trigger alongside the detector above. Desktop-only in practice - the native
            // Record/Ignore notification it calls into no-ops on iOS, which instead
            // schedules local notifications from the frontend on each foreground (see
            // `frontend/src/lib/calendarReminders.ts`). Spawned unconditionally rather than
            // gated on a startup preference snapshot: the poller re-reads
            // `show_meeting_reminders` from disk every cycle, so toggling it in settings
            // takes effect within one cycle instead of needing a restart.
            #[cfg(not(target_os = "ios"))]
            calendar_reminder::start(&_app.handle().clone());

            // "Import finished" and "Recording paused by a call" notifications, raised from
            // events other modules already emit.
            notifications::events::listen(&_app.handle().clone());
            audio::retranscription::listen_cloud_jobs(&_app.handle().clone());

            Ok(())
        })
        .on_window_event(|window, event| {
            // "Outcome ready" only notifies when the app is not in front.
            if let tauri::WindowEvent::Focused(focused) = event {
                if window.label() == "main" {
                    notifications::outcome_ready::set_foreground(*focused);
                    if *focused {
                        // Skjald Cloud jobs that finished while the window was in the background.
                        let cloud_app = window.app_handle().clone();
                        tauri::async_runtime::spawn(async move {
                            record_flow::cloud_process::resume_pending(&cloud_app).await;
                        });
                    }
                }
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    if let Err(e) = window.hide() {
                        log::error!("Failed to hide main window on close request: {}", e);
                    } else {
                        log::info!("Main window hidden to tray on close request");
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            start_recording,
            stop_recording,
            is_recording,
            dictation::commands::get_dictation_preferences,
            dictation::commands::set_dictation_fallback_shortcut,
            dictation::commands::set_dictation_language,
            dictation::commands::get_dictation_language,
            dictation::commands::start_shortcut_capture,
            dictation::commands::commit_shortcut_capture,
            dictation::commands::cancel_shortcut_capture,
            dictation::commands::get_dictation_backend_status,
            dictation::commands::retry_native_dictation_backend,
            dictation::hud::set_meeting_hud_active,
            dictation::hud::set_dictation_hud_hot_rect,
            dictation::hud::set_dictation_hud_passthrough,
            // App preferences commands (autostart, always-show-HUD, show-in-dock, auto-add-to-dictionary)
            app_preferences::get_app_preferences,
            app_preferences::set_app_preferences,
            app_preferences::get_theme_preference,
            app_preferences::set_theme_preference,
            app_preferences::set_show_in_dock,
            tray::get_menu_bar_icon,
            tray::set_menu_bar_icon,
            app_preferences::set_always_show_hud,
            app_preferences::set_auto_detect_meetings,
            dictionary::commands::list_dictionary_terms,
            dictionary::commands::api_create_dictionary_term,
            dictionary::commands::api_line_suggestions,
            dictionary::commands::update_dictionary_term,
            dictionary::commands::delete_dictionary_term,
            dictation::commands::start_dictation_from_hud,
            dictation::commands::stop_dictation_from_hud,
            dictation::commands::list_dictations,
            dictation::commands::delete_dictation,
            get_transcription_status,
            read_audio_file,
            save_transcript,
            analytics::commands::init_analytics,
            analytics::commands::disable_analytics,
            analytics::commands::track_event,
            analytics::commands::identify_user,
            analytics::commands::track_meeting_started,
            analytics::commands::track_recording_started,
            analytics::commands::track_recording_stopped,
            analytics::commands::track_meeting_deleted,
            analytics::commands::track_settings_changed,
            analytics::commands::track_feature_used,
            analytics::commands::is_analytics_enabled,
            analytics::commands::start_analytics_session,
            analytics::commands::end_analytics_session,
            analytics::commands::track_daily_active_user,
            analytics::commands::track_user_first_launch,
            analytics::commands::is_analytics_session_active,
            analytics::commands::track_summary_generation_started,
            analytics::commands::track_summary_generation_completed,
            analytics::commands::track_summary_regenerated,
            analytics::commands::track_model_changed,
            analytics::commands::track_custom_prompt_used,
            analytics::commands::track_meeting_ended,
            analytics::commands::track_analytics_enabled,
            analytics::commands::track_analytics_disabled,
            analytics::commands::track_analytics_transparency_viewed,
            whisper_engine::commands::whisper_init,
            whisper_engine::commands::whisper_get_available_models,
            whisper_engine::commands::whisper_load_model,
            whisper_engine::commands::whisper_get_current_model,
            whisper_engine::commands::whisper_is_model_loaded,
            whisper_engine::commands::whisper_has_available_models,
            whisper_engine::commands::whisper_validate_model_ready,
            whisper_engine::commands::whisper_transcribe_audio,
            whisper_engine::commands::whisper_get_models_directory,
            whisper_engine::commands::whisper_download_model,
            whisper_engine::commands::whisper_cancel_download,
            whisper_engine::commands::whisper_delete_corrupted_model,
            // Parakeet engine commands
            parakeet_engine::commands::parakeet_init,
            parakeet_engine::commands::parakeet_get_available_models,
            parakeet_engine::commands::parakeet_load_model,
            parakeet_engine::commands::parakeet_get_current_model,
            parakeet_engine::commands::parakeet_is_model_loaded,
            parakeet_engine::commands::parakeet_has_available_models,
            parakeet_engine::commands::parakeet_validate_model_ready,
            parakeet_engine::commands::parakeet_transcribe_audio,
            parakeet_engine::commands::parakeet_get_models_directory,
            parakeet_engine::commands::parakeet_download_model,
            parakeet_engine::commands::parakeet_retry_download,
            parakeet_engine::commands::parakeet_cancel_download,
            parakeet_engine::commands::parakeet_delete_corrupted_model,
            parakeet_engine::commands::open_parakeet_models_folder,
            // Parallel processing commands
            whisper_engine::parallel_commands::initialize_parallel_processor,
            whisper_engine::parallel_commands::start_parallel_processing,
            whisper_engine::parallel_commands::pause_parallel_processing,
            whisper_engine::parallel_commands::resume_parallel_processing,
            whisper_engine::parallel_commands::stop_parallel_processing,
            whisper_engine::parallel_commands::get_parallel_processing_status,
            whisper_engine::parallel_commands::get_system_resources,
            whisper_engine::parallel_commands::check_resource_constraints,
            whisper_engine::parallel_commands::calculate_optimal_workers,
            whisper_engine::parallel_commands::prepare_audio_chunks,
            whisper_engine::parallel_commands::test_parallel_processing_setup,
            get_audio_devices,
            trigger_microphone_permission,
            get_microphone_permission,
            start_notification_system,
            start_recording_with_devices,
            start_recording_with_devices_and_meeting,
            start_audio_level_monitoring,
            stop_audio_level_monitoring,
            is_audio_level_monitoring,
            // Recording pause/resume commands
            audio::recording_commands::skip_transcription_drain,
            audio::recording_commands::pause_recording,
            audio::recording_commands::recording_arm_persistence_hold,
            audio::recording_commands::recording_add_marker,
            audio::recording_commands::recording_add_note,
            audio::recording_commands::recording_persistence_state,
            audio::recording_commands::recording_release_persistence_hold,
            audio::recording_commands::recording_discard_held,
            audio::recording_commands::resume_recording,
            audio::recording_commands::is_recording_paused,
            audio::recording_commands::get_recording_state,
            audio::recording_commands::get_meeting_folder_path,
            // Reload sync commands (retrieve transcript history and meeting name)
            audio::recording_commands::get_transcript_history,
            audio::recording_commands::get_recording_meeting_name,
            // Playback device detection (Bluetooth warning)
            audio::recording_commands::get_active_audio_output,
            // Audio recovery commands (for transcript recovery feature)
            audio::incremental_saver::recover_audio_from_checkpoints,
            audio::incremental_saver::cleanup_checkpoints,
            audio::incremental_saver::has_audio_checkpoints,
            console_utils::show_console,
            console_utils::hide_console,
            console_utils::toggle_console,
            ollama::get_ollama_models,
            ollama::pull_ollama_model,
            ollama::delete_ollama_model,
            ollama::get_ollama_model_context,
            openai::openai::get_openai_models,
            anthropic::anthropic::get_anthropic_models,
            groq::groq::get_groq_models,
            api::api_get_meetings,
            api::api_search_transcripts,
            api::api_get_profile,
            api::api_save_profile,
            api::api_update_profile,
            api::api_get_model_config,
            api::api_save_model_config,
            api::api_get_api_key,
            // api::api_get_auto_generate_setting,
            // api::api_save_auto_generate_setting,
            api::api_get_transcript_config,
            api::api_save_transcript_config,
            api::api_get_transcript_api_key,
            api::api_get_recommended_transcript_engine,
            api::api_delete_meeting,
            api::api_get_meeting,
            api::api_get_meeting_metadata,
            api::api_get_meeting_transcripts,
            api::api_save_meeting_title,
            api::api_save_transcript,
            api::api_update_transcript_segments,
            api::api_rename_speaker,
            api::api_reassign_transcript_speaker,
            api::open_meeting_folder,
            api::test_backend_connection,
            api::debug_backend_connection,
            api::open_external_url,
            // Custom OpenAI commands
            api::api_save_custom_openai_config,
            api::api_get_custom_openai_config,
            api::api_test_custom_openai_connection,
            // Summary commands
            summary::commands::api_process_transcript,
            summary::commands::api_get_summary,
            summary::commands::api_save_meeting_summary,
            summary::commands::api_get_meeting_summary_language,
            summary::commands::api_save_meeting_summary_language,
            summary::commands::api_get_meeting_detected_summary_language,
            summary::commands::api_save_meeting_detected_summary_language,
            summary::commands::api_detect_transcript_summary_language,
            summary::commands::api_cancel_summary,
            // Template commands
            summary::template_commands::api_list_templates,
            summary::template_commands::api_get_template_details,
            summary::template_commands::api_validate_template,
            // Built-in AI commands
            summary::summary_engine::commands::builtin_ai_list_models,
            summary::summary_engine::commands::builtin_ai_get_model_info,
            summary::summary_engine::commands::builtin_ai_download_model,
            summary::summary_engine::commands::builtin_ai_cancel_download,
            summary::summary_engine::commands::builtin_ai_delete_model,
            summary::summary_engine::commands::builtin_ai_is_model_ready,
            summary::summary_engine::commands::builtin_ai_get_available_summary_model,
            summary::summary_engine::commands::builtin_ai_get_recommended_model,
            openrouter::get_openrouter_models,
            audio::recording_preferences::get_recording_preferences,
            audio::recording_preferences::set_recording_preferences,
            audio::recording_preferences::get_default_recordings_folder_path,
            audio::recording_preferences::open_recordings_folder,
            audio::recording_preferences::select_recording_folder,
            audio::recording_preferences::get_available_audio_backends,
            audio::recording_preferences::get_current_audio_backend,
            audio::recording_preferences::set_audio_backend,
            audio::recording_preferences::get_audio_backend_info,
            // Language preference commands
            set_language_preference,
            recording_health::set_recording_language,
            recording_health::recording_storage_status,
            transcript_language_preferences::get_transcript_language_preferences,
            transcript_language_preferences::set_transcript_default_language,
            transcript_language_preferences::set_transcript_quick_select_languages,
            // Notification system commands
            notifications::commands::notification_permission_state,
            notifications::commands::get_notification_settings,
            notifications::commands::set_notification_settings,
            notifications::commands::request_notification_permission,
            notifications::commands::show_notification,
            notifications::commands::show_test_notification,
            notifications::commands::is_dnd_active,
            notifications::commands::get_system_dnd_status,
            notifications::commands::set_manual_dnd,
            notifications::commands::set_notification_consent,
            notifications::commands::clear_notifications,
            notifications::commands::is_notification_system_ready,
            notifications::commands::initialize_notification_manager_manual,
            notifications::commands::test_notification_with_auto_consent,
            notifications::commands::get_notification_stats,
            // System audio capture commands
            audio::system_audio_commands::start_system_audio_capture_command,
            audio::system_audio_commands::list_system_audio_devices_command,
            audio::system_audio_commands::check_system_audio_permissions_command,
            audio::system_audio_commands::start_system_audio_monitoring,
            audio::system_audio_commands::stop_system_audio_monitoring,
            audio::system_audio_commands::get_system_audio_monitoring_status,
            // Screen Recording permission commands
            audio::permissions::check_screen_recording_permission_command,
            audio::permissions::request_screen_recording_permission_command,
            audio::permissions::trigger_system_audio_permission_command,
            audio::call_audio_permission::api_get_call_audio_permission,
            audio::call_audio_permission::api_request_call_audio_permission,
            // Database import commands
            database::commands::check_first_launch,
            database::commands::select_legacy_database_path,
            database::commands::detect_legacy_database,
            database::commands::check_default_legacy_database,
            database::commands::check_homebrew_database,
            database::commands::import_and_initialize_database,
            database::commands::initialize_fresh_database,
            // Database and Models path commands
            database::commands::get_database_directory,
            database::commands::open_database_folder,
            whisper_engine::commands::open_models_folder,
            // Onboarding commands
            onboarding::get_onboarding_status,
            onboarding::save_onboarding_status_cmd,
            onboarding::reset_onboarding_status_cmd,
            onboarding::complete_onboarding,
            // System settings commands
            #[cfg(target_os = "macos")]
            utils::open_system_settings,
            // Retranscription commands
            audio::retranscription::start_retranscription_command,
            audio::retranscription::cancel_retranscription_command,
            audio::retranscription::is_retranscription_in_progress_command,
            record_flow::transcribe_rest::api_transcribe_rest,
            // Speaker diarization command
            audio::diarization::start_diarization,
            audio::diarization::api_set_expected_speakers,
            // Import audio commands
            audio::import::select_and_validate_audio_command,
            audio::import::validate_audio_file_command,
            audio::import::attach_recording_command,
            audio::import::start_import_audio_command,
            audio::import::cancel_import_command,
            audio::import::is_import_in_progress_command,
            // Webhook commands
            webhooks::commands::api_create_webhook,
            webhooks::commands::api_list_webhooks,
            webhooks::commands::api_update_webhook,
            webhooks::commands::api_delete_webhook,
            webhooks::commands::api_toggle_webhook,
            webhooks::commands::api_regenerate_webhook_secret,
            webhooks::commands::api_send_test_webhook_ping,
            webhooks::commands::api_list_webhook_deliveries,
            webhooks::commands::api_retry_webhook_delivery,
            webhooks::commands::api_list_destinations,
            webhooks::commands::api_generate_webhook_secret,
            webhooks::commands::api_create_destination,
            webhooks::commands::api_update_destination,
            webhooks::commands::api_set_destination_rule,
            webhooks::commands::api_test_destination,
            api::session_commands::api_list_tags,
            api::session_commands::api_create_tag,
            api::session_commands::api_rename_tag,
            api::session_commands::api_delete_tag,
            api::session_commands::api_set_meeting_tag,
            api::session_commands::api_get_transcript_edits,
            api::session_commands::api_edit_transcript_line,
            api::session_commands::api_send_outcome,
            api::session_commands::api_list_meeting_sends,
            api::session_commands::api_get_timeline,
            api::session_commands::api_mark_meeting_opened,
            api::session_commands::api_save_recording_extras,
            api::session_commands::recording_set_calendar_event,
            api::session_commands::api_get_recording_extras,
            api::session_commands::api_write_outcome,
            api::session_commands::api_get_processing_info,
            api::session_commands::api_get_session,
            api::session_commands::api_add_session_note,
            api::session_commands::api_get_session_voices,
            api::session_commands::api_list_voices,
            api::session_commands::api_name_voice,
            api::session_commands::api_assign_known_voice,
            api::session_commands::api_claim_voice_as_me,
            api::session_commands::api_meeting_has_me,
            api::session_commands::api_system_user_name,
            hviske_engine::hviske_status,
            hviske_download::hviske_download_start,
            hviske_download::hviske_download_cancel,
            hviske_download::hviske_download_progress,
            voice_privacy::get_remember_voices,
            voice_privacy::set_remember_voices,
            voice_privacy::forget_voice_prints,
            own_voice::own_voice_status,
            own_voice::own_voice_record,
            own_voice::own_voice_forget,
            api::session_commands::api_search_moments,
            api::ask::api_ask,
            api::api_discard_recording_folder,
            notifications::outcome_ready::set_app_foreground,
            audio::ios_broadcast::call_audio_status,
            audio::ios_broadcast::call_audio_start_broadcast,
            recording_session::recording_session_start_activity,
            recording_session::recording_session_update_activity,
            recording_session::ios_haptic,
            recording_session::recording_session_end_activity,
            recording_session::recording_session_reactivate_audio,
            recording_session::recording_session_take_pending_actions,
            recording_session::recording_session_take_pending_stop,
            recording_session::recording_session_take_stopped_info,
            recording_session::recording_session_peek_pending_stop,
            watch_capture::watch_status,
            watch_capture::get_watch_settings,
            watch_capture::set_watch_settings,
            watch_capture::watch_sync_state,
            watch_capture::watch_consent_progress,
            storekit::storekit_products,
            storekit::storekit_purchase,
            storekit::storekit_restore,
            storekit::storekit_entitlements,
            storekit::storekit_manage_subscriptions,
            retention::api_get_retention,
            privacy::erasure::api_erasure_search,
            privacy::erasure::api_erasure_apply,
            privacy::erasure::api_list_erasure_receipts,
            privacy::wipe::api_delete_everything,
            privacy::record::api_get_processing_record,
            privacy::audit::api_get_audit_trail,
            retention::api_set_retention,
            retention::api_preview_retention,
            retention::api_set_hold,
            retention::api_get_storage,
            retention::api_free_up_audio,
            consent::api_get_consent_settings,
            consent::api_set_consent_settings,
            consent::api_get_announce_before_recording,
            consent::api_set_announce_before_recording,
            cloud_processing::api_get_process_on,
            cloud_processing::api_set_process_on,
            cloud_run::api_set_cloud_connection,
            cloud_run::api_clear_cloud_connection,
            cloud_account::api_set_cloud_service_url,
            cloud_account::api_cloud_status,
            cloud_account::api_cloud_sign_in_apple,
            cloud_account::api_cloud_email_start,
            cloud_account::api_cloud_email_verify,
            cloud_account::api_cloud_dev_sign_in,
            cloud_account::api_cloud_sign_out,
            cloud_account::api_cloud_delete_account,
            cloud_account::api_cloud_checkout,
            cloud_account::api_cloud_portal,
            cloud_account::api_cloud_prices,
            cloud_account::api_cloud_register_entitlement,
            record_flow::cloud_process::api_cloud_cancel_job,
            record_flow::cloud_process::api_cloud_resume_pending,
            export::api_export_session,
            export::api_export_email,
            export::export_deliver,
            // Local API commands
            local_api::commands::api_get_local_api_status,
            local_api::commands::api_enable_local_api,
            local_api::commands::api_disable_local_api,
            local_api::commands::api_set_local_api_port,
            local_api::commands::api_regenerate_local_api_key,
            // Calendar commands
            calendar::commands::api_get_calendar_connection_status,
            calendar::commands::api_connect_google_calendar,
            calendar::commands::api_disconnect_google_calendar,
            calendar::commands::api_get_calendar_attendee_suggestions,
            calendar::link::api_suggest_calendar_link,
            calendar::link::api_calendar_events_around,
            calendar::link::api_link_calendar_event,
            calendar::commands::api_get_upcoming_calendar_events,
            eventkit::eventkit_status,
            eventkit::eventkit_connect,
            eventkit::eventkit_disconnect,
            eventkit::eventkit_upcoming_events,
            eventkit::eventkit_set_reminder_config,
            eventkit::eventkit_take_pending_reminder_action,
            import_inbox::import_take_pending_file,
            import_inbox::import_discard_inbox_file,
            eventkit::eventkit_calendars,
            eventkit::eventkit_set_calendar_included,
            // Microsoft Calendar commands
            calendar::microsoft_commands::api_get_microsoft_calendar_connection_status,
            calendar::microsoft_commands::api_connect_microsoft_calendar,
            calendar::microsoft_commands::api_disconnect_microsoft_calendar,
            calendar::microsoft_commands::api_get_microsoft_calendar_attendee_suggestions,
            calendar::microsoft_commands::api_get_upcoming_microsoft_calendar_events,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app_handle, event| {
            match event {
                // A file sent to Skjald: Open in / Share (iOS), Open With / Dock drop (Mac).
                #[cfg(any(target_os = "macos", target_os = "ios"))]
                tauri::RunEvent::Opened { urls } => {
                    import_inbox::handle_opened(_app_handle, urls);
                }
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen { .. } => {
                    tray::focus_main_window(_app_handle);
                }
                tauri::RunEvent::Exit => {
                    log::info!("Application exiting, cleaning up resources...");
                    tauri::async_runtime::block_on(async {
                        // Clean up database connection and checkpoint WAL
                        if let Some(app_state) = _app_handle.try_state::<state::AppState>() {
                            log::info!("Starting database cleanup...");
                            if let Err(e) = app_state.db_manager.cleanup().await {
                                log::error!("Failed to cleanup database: {}", e);
                            } else {
                                log::info!("Database cleanup completed successfully");
                            }
                        } else {
                            log::warn!("AppState not available for database cleanup (likely first launch)");
                        }

                        // Clean up sidecar
                        log::info!("Cleaning up sidecar...");
                        if let Err(e) = summary::summary_engine::force_shutdown_sidecar().await {
                            log::error!("Failed to force shutdown sidecar: {}", e);
                        }
                    });
                    log::info!("Application cleanup complete");
                }
                _ => {}
            }
        });
}
