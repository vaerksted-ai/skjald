use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use chrono::Utc;
use log::{debug, error, info, warn};
use tauri::{AppHandle, Emitter, Manager, Runtime};
#[cfg(not(target_os = "ios"))]
use tauri_plugin_global_shortcut::Shortcut;
use uuid::Uuid;

use super::native_hotkey::{self, BackendStatus, CaptureTarget};
use super::preferences::{self, KeyChord};
use super::session::DictationSession;
use super::uia;
use super::{hud, register_shortcut};
use crate::app_preferences;
use crate::database::models::DictationEntry;
use crate::database::repositories::dictation::DictationRepository;
use crate::dictionary;
use crate::state::AppState;

static DICTATION_SESSION: Mutex<Option<DictationSession>> = Mutex::new(None);

/// Whether a dictation session is currently in progress - used by the meeting-recording
/// shutdown path to avoid unloading the shared transcription engine out from under an
/// active dictation session (see `audio::recording_commands::stop_recording`).
pub fn is_dictation_active() -> bool {
    DICTATION_SESSION.lock().unwrap().is_some()
}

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

/// Active dictation-scoped language preference, separate from the meeting-transcription
/// `crate::LANGUAGE_PREFERENCE` global - dictation and meeting transcription can use
/// different active languages even though both now share the same persisted default and
/// quick-select list (`crate::transcript_language_preferences`, configured from the single
/// Language settings page). Seeded from that shared default at startup (see
/// `seed_dictation_language`, called from `dictation::init`), then updated live via
/// `set_dictation_language` (the HUD's globe picker) for the rest of this app run.
static DICTATION_LANGUAGE: Mutex<String> = Mutex::new(String::new());

/// Called once from `dictation::init`, before any HUD interaction - not a tauri::command.
pub fn seed_dictation_language(language: String) {
    if let Ok(mut lang) = DICTATION_LANGUAGE.lock() {
        *lang = language;
    }
}

#[tauri::command]
pub async fn set_dictation_language<R: Runtime>(
    app: AppHandle<R>,
    language: String,
) -> Result<(), String> {
    {
        let mut lang = DICTATION_LANGUAGE
            .lock()
            .map_err(|e| format!("Failed to set dictation language: {}", e))?;
        *lang = language.clone();
    }
    info!("Dictation: active language set to '{}'", language);
    let _ = app.emit("dictation-language-changed", language);
    Ok(())
}

#[tauri::command]
pub async fn get_dictation_language() -> Result<String, String> {
    DICTATION_LANGUAGE
        .lock()
        .map(|lang| lang.clone())
        .map_err(|e| format!("Failed to read dictation language: {}", e))
}

/// Internal helper for use within Rust code (mirrors `crate::get_language_preference_internal`).
pub fn get_dictation_language_internal() -> Option<String> {
    DICTATION_LANGUAGE.lock().ok().map(|lang| lang.clone())
}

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

    let elapsed_ms = session.elapsed_ms();
    match session.stop(&app).await {
        Ok(text) if !text.is_empty() => {
            info!("Dictation: transcribed {} chars", text.chars().count());
            let text_for_snapshot = text.clone();
            let text_for_history = text.clone();
            match tokio::task::spawn_blocking(move || super::text_insert::insert_text_at_cursor(&text))
                .await
            {
                Ok(Ok(())) => {
                    save_dictation_history(&app, text_for_history, elapsed_ms).await;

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

    // When "always show HUD" is enabled, keep the overlay visible in its idle (clickable
    // mic) state instead of hiding it - otherwise fall back to the normal hide-after-
    // transcribing behavior, same as before the HUD gained click-to-start.
    if app_preferences::load_app_preferences(&app).always_show_hud {
        hud::show_idle(&app);
    } else {
        hud::hide(&app);
    }
    let _ = app.emit("dictation-transcribing-changed", false);
}

/// iOS-only: start/stop pair backing the Action Button "Quick Dictation to Clipboard"
/// App Intent (see `dictation::ffi`). Unlike `on_hotkey_pressed`/`on_hotkey_released`, these
/// return the transcript directly to the caller instead of pasting at a cursor - iOS has no
/// cross-app text insertion, so the caller (Swift) writes the result to `UIPasteboard` itself.
/// Share `DICTATION_SESSION`/`STARTING_SESSION` with the hotkey path so the two can never
/// race into two concurrent sessions.
#[cfg(target_os = "ios")]
pub(crate) async fn quick_dictation_start<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    if DICTATION_SESSION.lock().unwrap().is_some() {
        return Err("Dictation session already active".to_string());
    }
    if STARTING_SESSION.swap(true, Ordering::SeqCst) {
        return Err("Dictation session already starting".to_string());
    }

    match DictationSession::start(&app).await {
        Ok(session) => {
            *DICTATION_SESSION.lock().unwrap() = Some(session);
            STARTING_SESSION.store(false, Ordering::SeqCst);
            info!("Dictation: quick dictation started");
            Ok(())
        }
        Err(e) => {
            STARTING_SESSION.store(false, Ordering::SeqCst);
            error!("Dictation: failed to start quick dictation session: {}", e);
            Err(e.to_string())
        }
    }
}

/// iOS-only counterpart to `quick_dictation_start`. See its doc comment.
#[cfg(target_os = "ios")]
pub(crate) async fn quick_dictation_stop<R: Runtime>(app: AppHandle<R>) -> Result<String, String> {
    let session = { DICTATION_SESSION.lock().unwrap().take() };
    let Some(session) = session else {
        return Err("No active dictation session".to_string());
    };

    let elapsed_ms = session.elapsed_ms();
    match session.stop(&app).await {
        Ok(text) if !text.is_empty() => {
            info!("Dictation: quick dictation transcribed {} chars", text.chars().count());
            save_dictation_history(&app, text.clone(), elapsed_ms).await;
            Ok(text)
        }
        Ok(_) => {
            info!("Dictation: no speech detected, nothing to return");
            Ok(String::new())
        }
        Err(e) => {
            error!("Dictation: quick dictation transcription failed: {}", e);
            Err(e.to_string())
        }
    }
}

/// JS-callable wrappers around `quick_dictation_start`/`stop`/`is_dictation_active`, for the
/// frontend's `/quick-dictation` route (opened via the `skjalddictation://quick-dictation` deep
/// link - see the keyboard extension's `KeyboardViewController.swift`). Unlike the Action
/// Button's App Intent path (`dictation::ffi`), this is a normal app launch/foreground with the
/// webview already loading, so there's no need to bypass the JS IPC bridge here - the frontend
/// writes the returned transcript to the clipboard itself via `tauri-plugin-clipboard-manager`.
///
/// Defined on every platform (real logic on iOS, an error stub elsewhere) rather than
/// `#[cfg(target_os = "ios")]`-gating the items themselves, so the `generate_handler!` list in
/// `lib.rs` never needs its own conditional compilation - same pattern `register_shortcut`
/// already uses.
#[cfg(target_os = "ios")]
#[tauri::command]
pub async fn ios_quick_dictation_is_active() -> bool {
    is_dictation_active()
}

#[cfg(not(target_os = "ios"))]
#[tauri::command]
pub async fn ios_quick_dictation_is_active() -> bool {
    false
}

#[cfg(target_os = "ios")]
#[tauri::command]
pub async fn ios_quick_dictation_start<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    quick_dictation_start(app).await
}

#[cfg(not(target_os = "ios"))]
#[tauri::command]
pub async fn ios_quick_dictation_start<R: Runtime>(_app: AppHandle<R>) -> Result<(), String> {
    Err("Quick dictation is iOS-only".to_string())
}

#[cfg(target_os = "ios")]
#[tauri::command]
pub async fn ios_quick_dictation_stop<R: Runtime>(app: AppHandle<R>) -> Result<String, String> {
    quick_dictation_stop(app).await
}

#[cfg(not(target_os = "ios"))]
#[tauri::command]
pub async fn ios_quick_dictation_stop<R: Runtime>(_app: AppHandle<R>) -> Result<String, String> {
    Err("Quick dictation is iOS-only".to_string())
}

/// Thin wrapper so the HUD's mic icon can start a dictation session with a click,
/// in addition to the existing global hotkey. Delegates straight to `on_hotkey_pressed`,
/// so it shares the same `DICTATION_SESSION`/`STARTING_SESSION` guards - a click that
/// races with a hotkey press (or another click) is rejected the same way a repeat
/// hotkey press would be.
#[tauri::command]
pub async fn start_dictation_from_hud<R: Runtime>(app: AppHandle<R>) {
    on_hotkey_pressed(app).await;
}

/// Thin wrapper so the HUD's pill/X button can stop-and-finish a dictation session
/// (transcribe + paste) with a click. Delegates straight to `on_hotkey_released`.
#[tauri::command]
pub async fn stop_dictation_from_hud<R: Runtime>(app: AppHandle<R>) {
    on_hotkey_released(app).await;
}

/// Persists a finished dictation's transcribed text into the `dictations` table, for the
/// unified transcripts page. Best-effort: errors are logged and swallowed rather than
/// propagated, since this runs after the text has already been pasted and must never affect
/// that (already-completed) user-visible outcome.
async fn save_dictation_history<R: Runtime>(app: &AppHandle<R>, text: String, elapsed_ms: u128) {
    let Some(pool) = app.try_state::<AppState>().map(|s| s.db_manager.pool().clone()) else {
        debug!("Dictation: no db pool available, skipping dictation history save");
        return;
    };

    let id = format!("dictation-{}", Uuid::new_v4());
    let created_at = Utc::now().to_rfc3339();
    let duration_ms = i64::try_from(elapsed_ms).unwrap_or(i64::MAX);

    if let Err(e) = DictationRepository::insert(&pool, &id, &text, &created_at, Some(duration_ms)).await
    {
        warn!("Dictation: failed to save dictation history: {}", e);
    }
}

/// Checks whether the field from the previous dictation's paste was subsequently corrected
/// by the user, and if so, records the correction into the shared dictionary. Provider-
/// agnostic by construction: this only looks at the pasted text and the user's edit of it,
/// never at how the text was transcribed, so it applies equally whether Whisper, Parakeet,
/// or any other provider produced the original text.
async fn check_pending_correction<R: Runtime>(app: &AppHandle<R>) {
    if !app_preferences::load_app_preferences(app).auto_add_to_dictionary {
        debug!("Dictation: auto-add-to-dictionary is disabled, skipping correction check");
        return;
    }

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
pub async fn get_dictation_preferences<R: Runtime>(
    app: AppHandle<R>,
) -> Result<preferences::DictationPreferences, String> {
    Ok(preferences::load_dictation_preferences(&app))
}

#[tauri::command]
pub async fn set_dictation_fallback_shortcut<R: Runtime>(
    app: AppHandle<R>,
    shortcut: String,
) -> Result<(), String> {
    #[cfg(not(target_os = "ios"))]
    Shortcut::from_str(&shortcut).map_err(|e| format!("Invalid shortcut '{}': {}", shortcut, e))?;

    let mut prefs = preferences::load_dictation_preferences(&app);
    prefs.fallback_shortcut = shortcut.clone();
    preferences::save_dictation_preferences(&app, &prefs).map_err(|e| e.to_string())?;

    // Only swap the live OS-registered accelerator if it's actually the active backend -
    // registering it while the native listener is running would double-fire dictation.
    if native_hotkey::status().backend == native_hotkey::Backend::Fallback {
        register_shortcut(&app, &shortcut).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn parse_capture_target(target: &str) -> Result<CaptureTarget, String> {
    match target {
        "hold" => Ok(CaptureTarget::Hold),
        "handsfree" => Ok(CaptureTarget::HandsFree),
        other => Err(format!("Unknown shortcut capture target '{}'", other)),
    }
}

fn validate_captured_chord(
    target: CaptureTarget,
    chord: &KeyChord,
    current_hold: &KeyChord,
) -> Result<(), String> {
    match target {
        CaptureTarget::Hold => {
            if chord.keys.is_empty()
                || chord.keys.iter().any(|k| k == native_hotkey::EXTRA_TOKEN)
            {
                return Err("Hold shortcut must be one or more modifier keys (no Space)".to_string());
            }
            Ok(())
        }
        CaptureTarget::HandsFree => {
            let has_space = chord
                .keys
                .iter()
                .any(|k| k == native_hotkey::EXTRA_TOKEN);
            let mut without_space: Vec<String> = chord
                .keys
                .iter()
                .filter(|k| *k != native_hotkey::EXTRA_TOKEN)
                .cloned()
                .collect();
            without_space.sort();
            if !has_space || without_space != current_hold.keys {
                return Err(format!(
                    "Hands-free shortcut must be your hold shortcut ({}) plus Space",
                    current_hold.keys.join(" + ")
                ));
            }
            Ok(())
        }
    }
}

#[tauri::command]
pub async fn start_shortcut_capture(target: String) -> Result<(), String> {
    let target = parse_capture_target(&target)?;
    native_hotkey::start_capture(target).await
}

#[tauri::command]
pub async fn commit_shortcut_capture<R: Runtime>(
    app: AppHandle<R>,
    target: String,
) -> Result<KeyChord, String> {
    let target = parse_capture_target(&target)?;
    let chord = native_hotkey::finish_capture(true)
        .await?
        .ok_or_else(|| "No keys were captured".to_string())?;

    let mut prefs = preferences::load_dictation_preferences(&app);
    validate_captured_chord(target, &chord, &prefs.hold_shortcut)?;

    match target {
        CaptureTarget::Hold => prefs.hold_shortcut = chord.clone(),
        CaptureTarget::HandsFree => prefs.handsfree_shortcut = chord.clone(),
    }
    preferences::save_dictation_preferences(&app, &prefs).map_err(|e| e.to_string())?;
    native_hotkey::update_chords(prefs.hold_shortcut, prefs.handsfree_shortcut);
    Ok(chord)
}

#[tauri::command]
pub async fn cancel_shortcut_capture(reason: Option<String>) -> Result<(), String> {
    info!("Dictation: cancel_shortcut_capture invoked, reason={:?}", reason);
    native_hotkey::finish_capture(false).await?;
    Ok(())
}

#[tauri::command]
pub fn get_dictation_backend_status() -> BackendStatus {
    native_hotkey::status()
}

#[tauri::command]
pub fn retry_native_dictation_backend<R: Runtime>(app: AppHandle<R>) -> BackendStatus {
    native_hotkey::retry(&app)
}

/// Lists every persisted dictation, newest first, for the unified transcripts page.
#[tauri::command]
pub async fn list_dictations<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
) -> Result<Vec<DictationEntry>, String> {
    DictationRepository::list_all(state.db_manager.pool())
        .await
        .map_err(|e| e.to_string())
}

/// Deletes a single dictation by id from the unified transcripts page.
#[tauri::command]
pub async fn delete_dictation<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    DictationRepository::delete(state.db_manager.pool(), &id)
        .await
        .map_err(|e| e.to_string())
}
