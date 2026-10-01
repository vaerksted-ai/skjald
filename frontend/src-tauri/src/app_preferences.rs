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
    // Never hide both the Dock icon and the menu bar icon: the app would have no way back in.
    #[cfg(not(target_os = "ios"))]
    if !show && !crate::tray::menu_bar_icon_enabled(&app) {
        return Err("Turn on the menu bar icon first, so Skjald stays reachable.".into());
    }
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
    #[cfg(not(feature = "mas"))]
    {
        if always_show {
            crate::dictation::hud::show_idle(&app);
        } else {
            crate::dictation::hud::hide(&app);
        }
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


/// Appearance: `"system"` follows the OS, `"dark"` (the design's default look) and `"light"`
/// force one. Kept out of `AppPreferences` so older frontends that write the whole struct
/// cannot drop it. Stored under its own key in the same store.
pub fn normalize_theme(value: &str) -> &'static str {
    match value {
        "light" => "light",
        "dark" => "dark",
        _ => "system",
    }
}

pub fn load_theme_preference<R: Runtime>(app: &AppHandle<R>) -> String {
    app.store("app_preferences.json")
        .ok()
        .and_then(|store| store.get("theme"))
        .and_then(|v| v.as_str().map(|s| normalize_theme(s).to_string()))
        .unwrap_or_else(|| "system".to_string())
}

/// Pushes the choice to the native window so title bars and system controls match. iOS
/// has no per-window theme; the webview follows `<html class>` alone there.
#[cfg(not(target_os = "ios"))]
fn apply_window_theme<R: Runtime>(app: &AppHandle<R>, theme: &str) {
    use tauri::Manager;
    let native = match theme {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        _ => None,
    };
    if let Some(window) = app.get_webview_window("main") {
        if let Err(e) = window.set_theme(native) {
            warn!("AppPreferences: failed to set window theme: {}", e);
        }
    }
}

#[cfg(target_os = "ios")]
fn apply_window_theme<R: Runtime>(_app: &AppHandle<R>, _theme: &str) {}

/// Applies the saved choice at startup.
pub fn apply_saved_theme<R: Runtime>(app: &AppHandle<R>) {
    apply_window_theme(app, &load_theme_preference(app));
}

#[tauri::command]
pub async fn get_theme_preference<R: Runtime>(app: AppHandle<R>) -> Result<String, String> {
    Ok(load_theme_preference(&app))
}

#[tauri::command]
pub async fn set_theme_preference<R: Runtime>(
    app: AppHandle<R>,
    theme: String,
) -> Result<String, String> {
    let theme = normalize_theme(&theme).to_string();
    let store = app
        .store("app_preferences.json")
        .map_err(|e| format!("Failed to access preferences store: {}", e))?;
    store.set("theme", serde_json::Value::String(theme.clone()));
    store
        .save()
        .map_err(|e| format!("Failed to persist theme: {}", e))?;
    apply_window_theme(&app, &theme);
    let _ = app.emit("theme-changed", &theme);
    Ok(theme)
}

#[cfg(test)]
mod theme_tests {
    use super::normalize_theme;

    #[test]
    fn unknown_values_fall_back_to_system() {
        assert_eq!(normalize_theme("light"), "light");
        assert_eq!(normalize_theme("dark"), "dark");
        assert_eq!(normalize_theme("sepia"), "system");
        assert_eq!(normalize_theme(""), "system");
    }
}
