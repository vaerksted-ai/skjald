use anyhow::{anyhow, Result};
use log::warn;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Runtime};
use tauri_plugin_store::StoreExt;

#[cfg(not(target_os = "macos"))]
use tauri::Manager;

/// General, non-dictation-specific app settings persisted the same way as
/// `dictation::preferences::DictationPreferences` (see that module for the pattern this
/// mirrors): a JSON file managed through `tauri-plugin-store`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct AppPreferences {
    pub launch_at_startup: bool,
    pub always_show_hud: bool,
    pub show_in_dock: bool,
    pub auto_add_to_dictionary: bool,
    pub auto_detect_meetings: bool,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            launch_at_startup: false,
            always_show_hud: true,
            show_in_dock: true,
            auto_add_to_dictionary: true,
            // Background window-polling is privacy-adjacent, so this stays opt-in rather
            // than silently on.
            auto_detect_meetings: false,
        }
    }
}

pub fn load_app_preferences<R: Runtime>(app: &AppHandle<R>) -> AppPreferences {
    let store = match app.store("app_preferences.json") {
        Ok(store) => store,
        Err(e) => {
            warn!(
                "AppPreferences: failed to access preferences store: {}, using defaults",
                e
            );
            return AppPreferences::default();
        }
    };

    let Some(value) = store.get("preferences") else {
        return AppPreferences::default();
    };

    match serde_json::from_value::<AppPreferences>(value.clone()) {
        Ok(prefs) => prefs,
        Err(e) => {
            warn!(
                "AppPreferences: failed to deserialize preferences: {}, using defaults",
                e
            );
            AppPreferences::default()
        }
    }
}

pub fn save_app_preferences<R: Runtime>(app: &AppHandle<R>, prefs: &AppPreferences) -> Result<()> {
    let store = app
        .store("app_preferences.json")
        .map_err(|e| anyhow!("Failed to access preferences store: {}", e))?;
    let value = serde_json::to_value(prefs)?;
    store.set("preferences", value);
    store
        .save()
        .map_err(|e| anyhow!("Failed to persist preferences: {}", e))?;
    Ok(())
}

/// macOS: toggling the Dock icon is done via the app's activation policy - `Regular` shows
/// it in the Dock and Cmd+Tab switcher, `Accessory` hides it (menu-bar/tray-only style app).
#[cfg(target_os = "macos")]
pub fn apply_show_in_dock<R: Runtime>(app: &AppHandle<R>, show_in_dock: bool) {
    let policy = if show_in_dock {
        tauri::ActivationPolicy::Regular
    } else {
        tauri::ActivationPolicy::Accessory
    };
    if let Err(e) = app.set_activation_policy(policy) {
        warn!("AppPreferences: failed to set activation policy: {}", e);
    }
}

/// Windows/Linux: there's no literal Dock, so apply the closest equivalent - hide/show the
/// main window's taskbar entry (the same API the dictation HUD window already uses to stay
/// off the taskbar, see `dictation::hud`).
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub fn apply_show_in_dock<R: Runtime>(app: &AppHandle<R>, show_in_dock: bool) {
    if let Some(window) = app.get_webview_window("main") {
        if let Err(e) = window.set_skip_taskbar(!show_in_dock) {
            warn!("AppPreferences: failed to set taskbar visibility: {}", e);
        }
    }
}

/// iOS: no Dock, no taskbar, single foreground app - this preference has no effect.
#[cfg(target_os = "ios")]
pub fn apply_show_in_dock<R: Runtime>(_app: &AppHandle<R>, _show_in_dock: bool) {}

#[tauri::command]
pub async fn get_app_preferences<R: Runtime>(app: AppHandle<R>) -> Result<AppPreferences, String> {
    Ok(load_app_preferences(&app))
}

#[tauri::command]
pub async fn set_app_preferences<R: Runtime>(
    app: AppHandle<R>,
    preferences: AppPreferences,
) -> Result<(), String> {
    save_app_preferences(&app, &preferences).map_err(|e| e.to_string())
}

/// Applies the "show in Dock" / "show in Taskbar" preference immediately (in addition to
/// persisting it), so the toggle in Settings takes effect without requiring a restart.
#[tauri::command]
pub async fn set_show_in_dock<R: Runtime>(app: AppHandle<R>, show: bool) -> Result<(), String> {
    let mut prefs = load_app_preferences(&app);
    prefs.show_in_dock = show;
    save_app_preferences(&app, &prefs).map_err(|e| e.to_string())?;
    apply_show_in_dock(&app, show);
    Ok(())
}

/// Applies the "always show dictation bar" preference immediately (in addition to
/// persisting it), so toggling it in Settings shows/hides the HUD right away instead of
/// only taking effect the next time the app starts.
#[tauri::command]
pub async fn set_always_show_hud<R: Runtime>(
    app: AppHandle<R>,
    always_show: bool,
) -> Result<(), String> {
    let mut prefs = load_app_preferences(&app);
    prefs.always_show_hud = always_show;
    save_app_preferences(&app, &prefs).map_err(|e| e.to_string())?;
    if always_show {
        crate::dictation::hud::show_idle(&app);
    } else {
        crate::dictation::hud::hide(&app);
    }
    // The HUD window is created once at startup and never remounted, so it can't pick up
    // this preference change on its own - push it live (mirrors
    // `transcript-default-language-changed`) so the HUD's meeting-badge pin/hover logic
    // reacts immediately if this is toggled mid-meeting.
    let _ = app.emit("always-show-hud-changed", always_show);
    Ok(())
}

/// Applies the "auto-detect meetings" preference immediately (in addition to persisting
/// it), starting/stopping the background window-polling detector right away instead of
/// only taking effect the next time the app starts.
#[tauri::command]
pub async fn set_auto_detect_meetings<R: Runtime>(
    app: AppHandle<R>,
    enabled: bool,
) -> Result<(), String> {
    let mut prefs = load_app_preferences(&app);
    prefs.auto_detect_meetings = enabled;
    save_app_preferences(&app, &prefs).map_err(|e| e.to_string())?;
    if enabled {
        crate::meeting_detector::start(&app).await;
    } else {
        crate::meeting_detector::stop(&app).await;
    }
    Ok(())
}
