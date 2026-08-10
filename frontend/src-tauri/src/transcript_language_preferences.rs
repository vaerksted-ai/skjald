use anyhow::{anyhow, Result};
use log::warn;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Runtime};
use tauri_plugin_store::StoreExt;

/// Default language for meeting transcription/retranscription, summaries, and (via
/// `dictation::init` seeding `DICTATION_LANGUAGE`) dictation - all three share this one
/// stored default now. Distinct from `crate::LANGUAGE_PREFERENCE`, which holds the
/// *currently active* language for the next recording (seeded from this value, but
/// changeable per-session without touching the stored default).
pub const DEFAULT_TRANSCRIPT_LANGUAGE: &str = "auto";

fn default_transcript_language() -> String {
    DEFAULT_TRANSCRIPT_LANGUAGE.to_string()
}

/// Default/quick-select language preferences for meeting transcription and retranscription,
/// persisted the same way as `dictation::preferences::DictationPreferences` (see that module
/// for the pattern this mirrors): a JSON file managed through `tauri-plugin-store`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct TranscriptLanguagePreferences {
    #[serde(default = "default_transcript_language")]
    pub default_language: String,
    /// Language codes offered as quick-select options alongside the always-present
    /// "auto" / "auto-translate" entries, on the home page selector, the Retranscribe
    /// menu, and the Settings default-language picker.
    #[serde(default)]
    pub quick_select_languages: Vec<String>,
}

impl Default for TranscriptLanguagePreferences {
    fn default() -> Self {
        Self {
            default_language: default_transcript_language(),
            quick_select_languages: Vec::new(),
        }
    }
}

pub fn load_transcript_language_preferences<R: Runtime>(
    app: &AppHandle<R>,
) -> TranscriptLanguagePreferences {
    let store = match app.store("transcript_language_preferences.json") {
        Ok(store) => store,
        Err(e) => {
            warn!(
                "TranscriptLanguagePreferences: failed to access preferences store: {}, using defaults",
                e
            );
            return TranscriptLanguagePreferences::default();
        }
    };

    let Some(value) = store.get("preferences") else {
        return TranscriptLanguagePreferences::default();
    };

    match serde_json::from_value::<TranscriptLanguagePreferences>(value.clone()) {
        Ok(prefs) => prefs,
        Err(e) => {
            warn!(
                "TranscriptLanguagePreferences: failed to deserialize preferences: {}, using defaults",
                e
            );
            TranscriptLanguagePreferences::default()
        }
    }
}

pub fn save_transcript_language_preferences<R: Runtime>(
    app: &AppHandle<R>,
    prefs: &TranscriptLanguagePreferences,
) -> Result<()> {
    let store = app
        .store("transcript_language_preferences.json")
        .map_err(|e| anyhow!("Failed to access preferences store: {}", e))?;
    let value = serde_json::to_value(prefs)?;
    store.set("preferences", value);
    store
        .save()
        .map_err(|e| anyhow!("Failed to persist preferences: {}", e))?;
    Ok(())
}

#[tauri::command]
pub async fn get_transcript_language_preferences<R: Runtime>(
    app: AppHandle<R>,
) -> Result<TranscriptLanguagePreferences, String> {
    Ok(load_transcript_language_preferences(&app))
}

#[tauri::command]
pub async fn set_transcript_default_language<R: Runtime>(
    app: AppHandle<R>,
    language: String,
) -> Result<(), String> {
    let mut prefs = load_transcript_language_preferences(&app);
    prefs.default_language = language.clone();
    save_transcript_language_preferences(&app, &prefs).map_err(|e| e.to_string())?;
    // The dictation HUD window is created once at startup and never remounts, so it can't
    // pick up this Settings change by refetching on mount - push it live instead (mirrors
    // dictation::commands, whose own per-field events this preference now also covers).
    let _ = app.emit("transcript-default-language-changed", language);
    Ok(())
}

#[tauri::command]
pub async fn set_transcript_quick_select_languages<R: Runtime>(
    app: AppHandle<R>,
    languages: Vec<String>,
) -> Result<(), String> {
    let mut prefs = load_transcript_language_preferences(&app);
    prefs.quick_select_languages = languages.clone();
    save_transcript_language_preferences(&app, &prefs).map_err(|e| e.to_string())?;
    let _ = app.emit("transcript-quick-select-languages-changed", languages);
    Ok(())
}
