//! iPhone recording session: native events in, Live Activity out.
//!
//! On iOS, `tauri-plugin-recording-session` reports audio-session interruptions
//! (a phone call taking the microphone) and Stop taps on the Live Activity. A
//! dedicated thread long-polls the plugin and re-emits each event to the
//! webview as `recording-session-event`, where the recording screen pauses,
//! writes the gap, resumes, or stops. The Live Activity commands are no-ops on
//! every other platform, so the frontend can call them unconditionally.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};

/// Event name the webview listens for.
pub const EVENT: &str = "recording-session-event";

/// `kind`: `interruption_began` | `interruption_ended` | `stop_requested` |
/// `low_battery` | `start_requested` | `send_last_requested` | `ask_requested` | `max_duration_reached`.
///
/// The start and send ones come from outside the app (see `system_actions` below): the
/// Shortcuts / Control Center / Action button actions. `stop_requested` is the Live Activity's
/// Stop and the Shortcuts "Stop and write up"; the core performs that stop itself.
///
/// `low_battery` (iOS only, while a recording session is active, i.e. between
/// `recording_session_start_activity` and `..._end_activity`) carries `level`
/// (0..1) and fires once when the battery falls to 10% or less; it re-arms
/// above 15%. There is no such event on other platforms.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingSessionEvent {
    pub kind: String,
    #[serde(default)]
    pub should_resume: bool,
    /// Battery level 0..1; present on `low_battery` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<f64>,
}

/// Asks iOS for background time to finish a take after Stop. No-op off iOS.
pub fn begin_background_work<R: Runtime>(_app: &AppHandle<R>) {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        if let Err(e) = _app.recording_session().begin_background_work() {
            log::error!("recording-session: begin background work failed: {}", e);
        }
    }
}

/// Keeps the screen from auto-locking while it lives. Local processing (an outcome, an import, a
/// retranscription) takes minutes and cannot continue in the background, so the phone must not
/// go to sleep under it. Counted on the Swift side; dropping the guard lets go. No-op off iOS.
pub struct KeepAwake<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> KeepAwake<R> {
    pub fn new(app: &AppHandle<R>) -> Self {
        set_keep_awake(app, true);
        Self { app: app.clone() }
    }
}

impl<R: Runtime> Drop for KeepAwake<R> {
    fn drop(&mut self) {
        set_keep_awake(&self.app, false);
    }
}

fn set_keep_awake<R: Runtime>(_app: &AppHandle<R>, _enabled: bool) {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        if let Err(e) = _app.recording_session().keep_awake(_enabled) {
            log::warn!("recording-session: keep awake ({}) failed: {}", _enabled, e);
        }
    }
}

/// Gives the background time back once the take is saved and diarized. No-op off iOS.
pub fn end_background_work<R: Runtime>(_app: &AppHandle<R>) {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        if let Err(e) = _app.recording_session().end_background_work() {
            log::error!("recording-session: end background work failed: {}", e);
        }
    }
}

/// A recording that runs this long is stopped by the core (the "two hours in" notice's limit).
/// The audio keeps running with the screen locked, so without a cap a forgotten recording
/// would run until the battery or the storage ran out.
#[cfg(target_os = "ios")]
const MAX_RECORDING: std::time::Duration = std::time::Duration::from_secs(2 * 60 * 60);

/// Watches the running recording and stops it at `MAX_RECORDING`, in the core: the webview may
/// be suspended while the phone is locked. Wall-clock, so a pause does not extend it.
#[cfg(target_os = "ios")]
fn start_max_duration_watchdog<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Emitter;

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut started: Option<std::time::Instant> = None;
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            if !crate::audio::recording_commands::is_recording().await {
                started = None;
                continue;
            }
            let since = *started.get_or_insert_with(std::time::Instant::now);
            if since.elapsed() < MAX_RECORDING {
                continue;
            }
            started = None;
            log::warn!("recording-session: stopping a recording that reached {:?}", MAX_RECORDING);
            stop_from_outside(app.clone()).await;
            let event = RecordingSessionEvent { kind: "max_duration_reached".into(), should_resume: false, level: None };
            if let Err(e) = app.emit(EVENT, &event) {
                log::error!("recording-session: failed to emit {:?}: {}", event, e);
            }
        }
    });
}

/// Starts relaying native events. Call once, after the plugin is registered.
#[cfg(target_os = "ios")]
pub fn start_event_relay<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Emitter;
    use tauri_plugin_recording_session::RecordingSessionExt;

    start_max_duration_watchdog(app);

    let app = app.clone();
    std::thread::Builder::new()
        .name("recording-session-events".into())
        .spawn(move || loop {
            match app.recording_session().next_event() {
                Ok(event) => {
                    system_actions::remember(&event.kind);
                    // Stop from the Live Activity / Shortcuts must not depend on the webview: iOS
                    // suspends or reloads it while the app is in the background, and the audio
                    // keeps running. Stop in the core, like the tray does, then let the webview
                    // run its post-stop work (`recording-stop-complete`) whenever it is alive.
                    if event.kind == "stop_requested" {
                        let stop_app = app.clone();
                        tauri::async_runtime::spawn(async move { stop_from_outside(stop_app).await });
                    }
                    // Skjald Cloud: a push says a job finished; whoever resumes cloud jobs listens.
                    if event.kind == "cloud_push_received" {
                        let _ = app.emit(
                            crate::cloud_push_ios::PUSH_EVENT,
                            &crate::cloud_push_ios::CloudPushEvent { job_id: event.job_id.clone() },
                        );
                    }
                    let event = RecordingSessionEvent { kind: event.kind, should_resume: event.should_resume, level: event.level };
                    if let Err(e) = app.emit(EVENT, &event) {
                        log::error!("recording-session: failed to emit {:?}: {}", event, e);
                    }
                }
                Err(e) => {
                    // The plugin never rejects nextEvent; if it somehow does, back off
                    // rather than spinning.
                    log::error!("recording-session: nextEvent failed: {}", e);
                    std::thread::sleep(std::time::Duration::from_secs(5));
                }
            }
        })
        .expect("spawn recording-session event thread");
}

/// Stops the running recording for a Stop that came from outside the app, ends the Live
/// Activity (so it can never outlive the recording), and asks the webview to save the take.
#[cfg(target_os = "ios")]
async fn stop_from_outside<R: Runtime>(app: AppHandle<R>) {
    use tauri::{Emitter, Manager};
    use tauri_plugin_recording_session::RecordingSessionExt;

    if !crate::audio::recording_commands::is_recording().await {
        // Nothing to stop, but a stale activity may remain (Stop tapped after a reload).
        let _ = app.recording_session().end_activity();
        return;
    }
    let data_dir = match app.path().app_data_dir() {
        Ok(dir) => dir,
        Err(e) => {
            log::error!("recording-session: no app data dir for Stop: {}", e);
            return;
        }
    };
    if !crate::notifications::outcome_ready::is_foreground() {
        crate::audio::recording_commands::defer_transcription_on_next_stop();
    }
    let timestamp = chrono::Local::now().format("%Y-%m-%dT%H-%M-%S").to_string();
    let save_path = data_dir.join(format!("recording-{}.wav", timestamp));
    let result = crate::audio::recording_commands::stop_recording(
        app.clone(),
        crate::audio::recording_commands::RecordingArgs { save_path: save_path.to_string_lossy().to_string() },
    )
    .await;
    crate::audio::recording_commands::clear_deferred_transcription();
    if let Err(e) = app.recording_session().end_activity() {
        log::error!("recording-session: end activity after Stop failed: {}", e);
    }
    match result {
        Ok(()) => {
            // The webview may be suspended and miss the event below; keep the fact until it
            // asks (`recording_session_take_pending_stop`) so the take is still saved.
            stop_pending::set();
            if let Err(e) = app.emit("recording-stop-complete", true) {
                log::error!("recording-session: failed to emit recording-stop-complete: {}", e);
            }
        }
        Err(e) => log::error!("recording-session: Stop from outside failed: {}", e),
    }
}

#[cfg(not(target_os = "ios"))]
pub fn start_event_relay<R: Runtime>(_app: &AppHandle<R>) {}

/// Actions that start something the webview may not be ready to hear yet: a Shortcut or the
/// Action button that launches the app cold raises its event before any listener exists. The
/// event is also kept here for a minute, and the webview asks for what it missed
/// (`recording_session_take_pending_actions`) once it is up; an event it did hear is taken too,
/// so nothing runs twice.
pub mod system_actions {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// Older than this, the person has moved on.
    pub const MAX_AGE: Duration = Duration::from_secs(60);
    /// Kinds worth remembering: starting and sending make sense to run late; a stop
    /// only makes sense while a recording is running, which means the webview is up.
    pub const REMEMBERED: &[&str] = &["start_requested", "send_last_requested", "ask_requested"];

    static PENDING: Mutex<Vec<(Instant, String)>> = Mutex::new(Vec::new());

    pub fn remember(kind: &str) {
        if !REMEMBERED.contains(&kind) {
            return;
        }
        PENDING.lock().unwrap_or_else(|p| p.into_inner()).push((Instant::now(), kind.to_string()));
    }

    /// The remembered actions still fresh, each once.
    pub fn take() -> Vec<String> {
        take_from(&mut PENDING.lock().unwrap_or_else(|p| p.into_inner()), Instant::now())
    }

    fn take_from(pending: &mut Vec<(Instant, String)>, now: Instant) -> Vec<String> {
        let mut kinds: Vec<String> = Vec::new();
        for (at, kind) in pending.drain(..) {
            if now.duration_since(at) <= MAX_AGE && !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        kinds
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_fresh_actions_are_returned_and_each_once() {
            let now = Instant::now();
            let mut pending = vec![
                (now - Duration::from_secs(120), "start_requested".to_string()),
                (now - Duration::from_secs(5), "send_last_requested".to_string()),
                (now - Duration::from_secs(3), "send_last_requested".to_string()),
            ];
            assert_eq!(take_from(&mut pending, now), vec!["send_last_requested".to_string()]);
            assert!(pending.is_empty());
        }

        #[test]
        fn only_start_and_send_are_remembered() {
            assert!(REMEMBERED.contains(&"start_requested"));
            assert!(!REMEMBERED.contains(&"stop_requested"));
            }
    }
}

/// A Stop done by the core (Live Activity, Shortcuts, the two-hour limit) whose post-stop save
/// the webview has not run yet. Events are not queued, so a suspended webview never hears
/// `recording-stop-complete`; it collects this on mount and on returning to the foreground.
pub mod stop_pending {
    use std::sync::atomic::{AtomicBool, Ordering};

    static PENDING: AtomicBool = AtomicBool::new(false);

    pub fn set() {
        PENDING.store(true, Ordering::SeqCst);
    }
    pub fn take() -> bool {
        PENDING.swap(false, Ordering::SeqCst)
    }
    pub fn peek() -> bool {
        PENDING.load(Ordering::SeqCst)
    }
}

/// What the last Stop reported (folder, name, platform, times): the `recording-stopped` payload.
/// A suspended webview misses that event, and without the folder it decides there is nothing
/// to save, so the take is never written to the library. It collects this with the pending stop.
pub mod stopped_info {
    use std::sync::Mutex;

    static LAST: Mutex<Option<serde_json::Value>> = Mutex::new(None);

    pub fn set(info: serde_json::Value) {
        *LAST.lock().unwrap_or_else(|p| p.into_inner()) = Some(info);
    }
    pub fn take() -> Option<serde_json::Value> {
        LAST.lock().unwrap_or_else(|p| p.into_inner()).take()
    }
}

/// The `recording-stopped` payload of the last Stop, once; clears it.
#[tauri::command]
pub fn recording_session_take_stopped_info() -> Option<serde_json::Value> {
    stopped_info::take()
}

/// True once if a core-side Stop still needs its post-stop save; clears it.
#[tauri::command]
pub fn recording_session_take_pending_stop() -> bool {
    stop_pending::take()
}

/// Whether a core-side Stop still awaits its save, without clearing it.
#[tauri::command]
pub fn recording_session_peek_pending_stop() -> bool {
    stop_pending::peek()
}

/// What a Shortcut, the Action button or the Lock Screen / Control Center button asked for
/// while the webview was not listening: `start_requested`, `send_last_requested`.
#[tauri::command]
pub fn recording_session_take_pending_actions() -> Vec<String> {
    system_actions::take()
}

/// Hands the plugin's in-process llama.cpp to the summary engine, which on iOS
/// uses it in place of the llama-helper sidecar.
#[cfg(target_os = "ios")]
pub fn register_in_process_generator<R: Runtime>(app: &AppHandle<R>) {
    use crate::summary::summary_engine::client::{set_in_process_generator, InProcessGenerator};
    use tauri_plugin_recording_session::RecordingSessionExt;

    let generate_app = app.clone();
    let cancel_app = app.clone();
    set_in_process_generator(InProcessGenerator {
        generate: Box::new(move |request, id| {
            let _awake = KeepAwake::new(&generate_app);
            generate_app.recording_session().generate(request, id).map_err(|e| e.to_string())
        }),
        cancel: Box::new(move |id| {
            if let Err(e) = cancel_app.recording_session().cancel_generate(id) {
                log::error!("recording-session: cancelGenerate failed: {}", e);
            }
        }),
    });
}

#[cfg(not(target_os = "ios"))]
pub fn register_in_process_generator<R: Runtime>(_app: &AppHandle<R>) {}

/// Runs a blocking call into the Swift plugin off the main thread. A plain `fn` Tauri command
/// executes on the main thread, and `run_mobile_plugin` waits there for Swift to answer; a
/// handler that needs the main thread itself (ActivityKit, haptics) then never gets it, and iOS
/// kills the app when the scene-update watchdog runs out (the 0.4.1 crash logs: the main thread
/// parked in `recording_session_start_activity`).
#[cfg(target_os = "ios")]
async fn off_main<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(call).await.map_err(|e| e.to_string())?
}

/// Plays a haptic on iOS (`light`, `medium`, `soft`, `selection`, `success`, `warning`,
/// `error`); a no-op elsewhere.
#[tauri::command]
pub async fn ios_haptic<R: Runtime>(app: AppHandle<R>, kind: String) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        return off_main(move || app.recording_session().haptic(kind).map_err(|e| e.to_string())).await;
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app, kind);
        Ok(())
    }
}

/// Shows the recording Live Activity. `started_at_ms` is epoch milliseconds of
/// the recording start less any paused time, so the widget's timer matches.
#[tauri::command]
pub async fn recording_session_start_activity<R: Runtime>(
    app: AppHandle<R>,
    started_at_ms: f64,
    title: String,
) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        return off_main(move || {
            app.recording_session().start_activity(started_at_ms, title).map_err(|e| e.to_string())
        })
        .await;
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app, started_at_ms, title);
        Ok(())
    }
}

#[tauri::command]
pub async fn recording_session_update_activity<R: Runtime>(
    app: AppHandle<R>,
    paused: bool,
    started_at_ms: f64,
    elapsed_seconds: f64,
) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        return off_main(move || {
            app.recording_session()
                .update_activity(paused, started_at_ms, elapsed_seconds)
                .map_err(|e| e.to_string())
        })
        .await;
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app, paused, started_at_ms, elapsed_seconds);
        Ok(())
    }
}

#[tauri::command]
pub async fn recording_session_end_activity<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        return off_main(move || app.recording_session().end_activity().map_err(|e| e.to_string())).await;
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Ok(())
    }
}

/// Reactivates the audio session after an interruption, before resuming.
#[tauri::command]
pub async fn recording_session_reactivate_audio<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        return off_main(move || {
            app.recording_session().reactivate_audio_session().map_err(|e| e.to_string())
        })
        .await;
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Ok(())
    }
}
