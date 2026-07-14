pub mod commands;
pub mod hud;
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
use log::{error, info};
use tauri::{AppHandle, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

pub use session::DictationSession;

/// (Re)register the push-to-talk shortcut, replacing any previously registered one.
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

/// Called once during app setup: loads the persisted shortcut (or default) and registers it,
/// and creates the (hidden) HUD overlay window.
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    hud::create_hud_window(app);

    let prefs = preferences::load_dictation_preferences(app);
    if let Err(e) = register_shortcut(app, &prefs.shortcut) {
        error!("Dictation: failed to register initial shortcut: {}", e);
    }
}
