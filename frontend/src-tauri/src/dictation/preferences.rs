use anyhow::{anyhow, Result};
use log::{info, warn};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

pub const DEFAULT_SHORTCUT: &str = "Alt+Space";

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DictationPreferences {
    pub shortcut: String,
}

impl Default for DictationPreferences {
    fn default() -> Self {
        Self {
            shortcut: DEFAULT_SHORTCUT.to_string(),
        }
    }
}

pub fn load_dictation_preferences<R: Runtime>(app: &AppHandle<R>) -> DictationPreferences {
    let store = match app.store("dictation_preferences.json") {
        Ok(store) => store,
        Err(e) => {
            warn!(
                "Dictation: failed to access preferences store: {}, using defaults",
                e
            );
            return DictationPreferences::default();
        }
    };

    match store.get("preferences") {
        Some(value) => serde_json::from_value(value.clone()).unwrap_or_else(|e| {
            warn!(
                "Dictation: failed to deserialize preferences: {}, using defaults",
                e
            );
            DictationPreferences::default()
        }),
        None => DictationPreferences::default(),
    }
}

pub fn save_dictation_preferences<R: Runtime>(
    app: &AppHandle<R>,
    prefs: &DictationPreferences,
) -> Result<()> {
    let store = app
        .store("dictation_preferences.json")
        .map_err(|e| anyhow!("Failed to access preferences store: {}", e))?;
    let value = serde_json::to_value(prefs)?;
    store.set("preferences", value);
    store
        .save()
        .map_err(|e| anyhow!("Failed to persist preferences: {}", e))?;
    info!("Dictation: saved shortcut preference: {}", prefs.shortcut);
    Ok(())
}
