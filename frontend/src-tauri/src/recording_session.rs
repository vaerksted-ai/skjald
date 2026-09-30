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
/// `low_battery`.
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

/// Starts relaying native events. Call once, after the plugin is registered.
#[cfg(target_os = "ios")]
pub fn start_event_relay<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Emitter;
    use tauri_plugin_recording_session::RecordingSessionExt;

    let app = app.clone();
    std::thread::Builder::new()
        .name("recording-session-events".into())
        .spawn(move || loop {
            match app.recording_session().next_event() {
                Ok(event) => {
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

#[cfg(not(target_os = "ios"))]
pub fn start_event_relay<R: Runtime>(_app: &AppHandle<R>) {}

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

/// Shows the recording Live Activity. `started_at_ms` is epoch milliseconds of
/// the recording start less any paused time, so the widget's timer matches.
#[tauri::command]
pub fn recording_session_start_activity<R: Runtime>(
    app: AppHandle<R>,
    started_at_ms: f64,
    title: String,
) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        return app
            .recording_session()
            .start_activity(started_at_ms, title)
            .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app, started_at_ms, title);
        Ok(())
    }
}

#[tauri::command]
pub fn recording_session_update_activity<R: Runtime>(
    app: AppHandle<R>,
    paused: bool,
    started_at_ms: f64,
    elapsed_seconds: f64,
) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        return app
            .recording_session()
            .update_activity(paused, started_at_ms, elapsed_seconds)
            .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app, paused, started_at_ms, elapsed_seconds);
        Ok(())
    }
}

#[tauri::command]
pub fn recording_session_end_activity<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        return app.recording_session().end_activity().map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Ok(())
    }
}

/// Reactivates the audio session after an interruption, before resuming.
#[tauri::command]
pub fn recording_session_reactivate_audio<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        return app
            .recording_session()
            .reactivate_audio_session()
            .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Ok(())
    }
}
