use std::sync::Mutex;

use log::{error, info};
use tauri::{AppHandle, Emitter, Runtime};

use super::preferences::{self, DictationPreferences};
use super::session::DictationSession;
use super::{hud, register_shortcut};

static DICTATION_SESSION: Mutex<Option<DictationSession>> = Mutex::new(None);

/// Push-to-talk hotkey pressed: start a new dictation capture, unless one is already
/// in progress (ignore repeat-press events fired by OS key-repeat).
pub async fn on_hotkey_pressed<R: Runtime>(app: AppHandle<R>) {
    {
        let guard = DICTATION_SESSION.lock().unwrap();
        if guard.is_some() {
            return;
        }
    }

    match DictationSession::start(&app).await {
        Ok(session) => {
            *DICTATION_SESSION.lock().unwrap() = Some(session);
            info!("Dictation: hotkey pressed, recording started");
            hud::show_listening(&app);
            let _ = app.emit("dictation-listening-changed", true);
        }
        Err(e) => {
            error!("Dictation: failed to start session: {}", e);
            let _ = app.emit("dictation-error", e.to_string());
        }
    }
}

/// Push-to-talk hotkey released: stop capture, transcribe, and insert the result at
/// the cursor in whichever app is currently focused.
pub async fn on_hotkey_released<R: Runtime>(app: AppHandle<R>) {
    let session = { DICTATION_SESSION.lock().unwrap().take() };
    let Some(session) = session else {
        return;
    };

    let _ = app.emit("dictation-listening-changed", false);
    hud::show_transcribing(&app);
    let _ = app.emit("dictation-transcribing-changed", true);

    match session.stop(&app).await {
        Ok(text) if !text.is_empty() => {
            info!("Dictation: transcribed {} chars", text.chars().count());
            match tokio::task::spawn_blocking(move || super::text_insert::insert_text_at_cursor(&text))
                .await
            {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    error!("Dictation: failed to insert text: {}", e);
                    let _ = app.emit("dictation-error", e.to_string());
                }
                Err(e) => {
                    error!("Dictation: text insertion task panicked: {}", e);
                }
            }
        }
        Ok(_) => {
            info!("Dictation: no speech detected, nothing to insert");
        }
        Err(e) => {
            error!("Dictation: transcription failed: {}", e);
            let _ = app.emit("dictation-error", e.to_string());
        }
    }

    hud::hide(&app);
    let _ = app.emit("dictation-transcribing-changed", false);
}

#[tauri::command]
pub async fn get_dictation_shortcut<R: Runtime>(app: AppHandle<R>) -> Result<String, String> {
    Ok(preferences::load_dictation_preferences(&app).shortcut)
}

#[tauri::command]
pub async fn set_dictation_shortcut<R: Runtime>(
    app: AppHandle<R>,
    shortcut: String,
) -> Result<(), String> {
    register_shortcut(&app, &shortcut).map_err(|e| e.to_string())?;
    let prefs = DictationPreferences {
        shortcut: shortcut.clone(),
    };
    preferences::save_dictation_preferences(&app, &prefs).map_err(|e| e.to_string())?;
    Ok(())
}
