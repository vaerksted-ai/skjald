use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use log::{debug, error, info};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use super::preferences::{self, DictationPreferences};
use super::session::DictationSession;
use super::uia;
use super::{hud, register_shortcut};
use crate::dictionary;
use crate::state::AppState;

static DICTATION_SESSION: Mutex<Option<DictationSession>> = Mutex::new(None);

/// Claimed for the entire duration of `on_hotkey_pressed`, from before its first `.await`
/// until the session is either stored or the attempt fails - closes the TOCTOU window that
/// `DICTATION_SESSION.is_some()` alone leaves open across `check_pending_correction().await`
/// and `DictationSession::start().await`, which a rapid double-press could otherwise land in.
static STARTING_SESSION: AtomicBool = AtomicBool::new(false);

/// A snapshot of the field Skjald pasted dictated text into, taken right after the paste,
/// so a later hotkey press can re-read the same field and detect whether the user corrected
/// anything - the write side of the shared dictionary now runs entirely off this signal.
struct PendingSnapshot {
    runtime_id: Vec<i32>,
    full_text_after_paste: String,
    inserted_text: String,
}

static PENDING_SNAPSHOT: Mutex<Option<PendingSnapshot>> = Mutex::new(None);

/// Push-to-talk hotkey pressed: start a new dictation capture, unless one is already
/// in progress (ignore repeat-press events fired by OS key-repeat).
pub async fn on_hotkey_pressed<R: Runtime>(app: AppHandle<R>) {
    if DICTATION_SESSION.lock().unwrap().is_some() {
        return;
    }
    // Claim the "starting a session" slot before any `.await` point, so a second hotkey
    // press arriving while this one is still mid-start (e.g. during check_pending_correction
    // or DictationSession::start) sees the claim and bails instead of racing to also start.
    if STARTING_SESSION.swap(true, Ordering::SeqCst) {
        return;
    }

    check_pending_correction(&app).await;

    match DictationSession::start(&app).await {
        Ok(session) => {
            *DICTATION_SESSION.lock().unwrap() = Some(session);
            STARTING_SESSION.store(false, Ordering::SeqCst);
            info!("Dictation: hotkey pressed, recording started");
            hud::show_listening(&app);
            let _ = app.emit("dictation-listening-changed", true);
        }
        Err(e) => {
            STARTING_SESSION.store(false, Ordering::SeqCst);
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
            let text_for_snapshot = text.clone();
            match tokio::task::spawn_blocking(move || super::text_insert::insert_text_at_cursor(&text))
                .await
            {
                Ok(Ok(())) => {
                    if let Some(snapshot) =
                        tokio::task::spawn_blocking(uia::snapshot_focused_element)
                            .await
                            .ok()
                            .flatten()
                    {
                        *PENDING_SNAPSHOT.lock().unwrap() = Some(PendingSnapshot {
                            runtime_id: snapshot.runtime_id,
                            full_text_after_paste: snapshot.full_text,
                            inserted_text: text_for_snapshot,
                        });
                    }
                }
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

/// Checks whether the field from the previous dictation's paste was subsequently corrected
/// by the user, and if so, records the correction into the shared dictionary. Provider-
/// agnostic by construction: this only looks at the pasted text and the user's edit of it,
/// never at how the text was transcribed, so it applies equally whether Whisper, Parakeet,
/// or any other provider produced the original text.
async fn check_pending_correction<R: Runtime>(app: &AppHandle<R>) {
    let Some(pending) = PENDING_SNAPSHOT.lock().unwrap().take() else {
        debug!("Dictation: no pending snapshot to check for corrections");
        return;
    };

    let runtime_id = pending.runtime_id.clone();
    let current_text = tokio::task::spawn_blocking(move || uia::read_current_text(&runtime_id))
        .await
        .ok()
        .flatten();

    let Some(current_text) = current_text else {
        debug!("Dictation: could not re-read the pasted field, skipping correction check");
        return;
    };
    if current_text == pending.full_text_after_paste {
        debug!("Dictation: pasted field text is unchanged, no correction to check");
        return;
    }

    let Some(pool) = app.try_state::<AppState>().map(|s| s.db_manager.pool().clone()) else {
        debug!("Dictation: no db pool available, skipping correction check");
        return;
    };

    let corrections = dictionary::correction::detect_corrections(
        &pending.full_text_after_paste,
        &current_text,
        &pending.inserted_text,
    );
    debug!(
        "Dictation: field text changed, detect_corrections found {} correction(s)",
        corrections.len()
    );
    for correction in corrections {
        dictionary::contribute_correction(&pool, &correction.misheard, &correction.corrected, "dictation")
            .await;
    }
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
