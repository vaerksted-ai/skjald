pub mod commands;
pub mod hud;
pub mod native_hotkey;
pub mod preferences;
pub mod session;
pub mod text_insert;

#[cfg(target_os = "windows")]
#[path = "uia_windows.rs"]
mod uia;
#[cfg(not(target_os = "windows"))]
#[path = "uia_stub.rs"]
mod uia;

use std::str::FromStr;

use anyhow::{anyhow, Result};
#[cfg(not(target_os = "ios"))]
use log::info;
use tauri::{AppHandle, Runtime};
#[cfg(not(target_os = "ios"))]
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

pub use session::DictationSession;

/// (Re)register the push-to-talk shortcut, replacing any previously registered one.
#[cfg(not(target_os = "ios"))]
pub fn register_shortcut<R: Runtime>(app: &AppHandle<R>, shortcut_str: &str) -> Result<()> {
    let shortcut = Shortcut::from_str(shortcut_str)
        .map_err(|e| anyhow!("Invalid shortcut '{}': {}", shortcut_str, e))?;

    let manager = app.global_shortcut();
    let _ = manager.unregister_all();

    manager
        .on_shortcut(shortcut, move |app, _shortcut, event| {
            let app = app.clone();
            match event.state() {
                ShortcutState::Pressed => {
                    tauri::async_runtime::spawn(async move {
                        commands::on_hotkey_pressed(app).await;
                    });
                }
                ShortcutState::Released => {
                    tauri::async_runtime::spawn(async move {
                        commands::on_hotkey_released(app).await;
                    });
                }
            }
        })
        .map_err(|e| anyhow!("Failed to register shortcut '{}': {}", shortcut_str, e))?;

    info!("Dictation: registered push-to-talk shortcut '{}'", shortcut_str);
    Ok(())
}

/// iOS: global hotkeys have no equivalent in the sandboxed, single-foreground-app model.
#[cfg(target_os = "ios")]
pub fn register_shortcut<R: Runtime>(_app: &AppHandle<R>, _shortcut_str: &str) -> Result<()> {
    Err(anyhow!("Global shortcuts are not supported on iOS"))
}

/// Called once during app setup: creates the (initially hidden) HUD overlay window and
/// installs the dictation trigger - the native modifier-only listener when available,
/// falling back to the legacy accelerator-based shortcut otherwise.
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    // Mac App Store build: the sandbox forbids typing into other apps and watching the keyboard,
    // and the HUD's transparent window needs Tauri's private API. Dictation is simply off.
    #[cfg(feature = "mas")]
    {
        let _ = app;
        return;
    }
    #[cfg(not(feature = "mas"))]
    init_enabled(app);
}

#[cfg(not(feature = "mas"))]
fn init_enabled<R: Runtime>(app: &AppHandle<R>) {
    hud::create_hud_window(app);
    native_hotkey::install(app);
    // Dictation's default language now comes from the same Language settings page as
    // transcription/summary (see `crate::transcript_language_preferences`) rather than a
    // separate dictation-only preference.
    commands::seed_dictation_language(
        crate::transcript_language_preferences::load_transcript_language_preferences(app)
            .default_language,
    );
}
