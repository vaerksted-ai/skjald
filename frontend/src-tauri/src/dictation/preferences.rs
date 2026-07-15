use anyhow::{anyhow, Result};
use log::{info, warn};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

/// Accelerator string used only when the native modifier-only listener can't run
/// (e.g. macOS Input Monitoring not yet granted, or the Windows hook failed to install).
pub const DEFAULT_FALLBACK_SHORTCUT: &str = "Alt+Space";

/// Seeds the dictation-scoped runtime language at app startup (see
/// `dictation::commands::seed_dictation_language`); also the value shown as "Default
/// language" in Settings. Distinct from `crate::LANGUAGE_PREFERENCE`, which drives
/// meeting transcription.
pub const DEFAULT_DICTATION_LANGUAGE: &str = "en";

fn default_dictation_language() -> String {
    DEFAULT_DICTATION_LANGUAGE.to_string()
}

/// A set of simultaneously-held key tokens (e.g. `["Control", "Super"]`). Order doesn't
/// matter for matching - `normalize()` keeps the vector sorted so two chords with the
/// same keys always compare equal regardless of press order.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct KeyChord {
    pub keys: Vec<String>,
}

impl KeyChord {
    pub fn new(keys: &[&str]) -> Self {
        let mut keys: Vec<String> = keys.iter().map(|s| s.to_string()).collect();
        keys.sort();
        Self { keys }
    }

    pub fn normalize(&mut self) {
        self.keys.sort();
    }
}

#[cfg(target_os = "macos")]
pub fn default_hold_shortcut() -> KeyChord {
    KeyChord::new(&["Fn"])
}

#[cfg(target_os = "macos")]
pub fn default_handsfree_shortcut() -> KeyChord {
    KeyChord::new(&["Fn", "Space"])
}

#[cfg(not(target_os = "macos"))]
pub fn default_hold_shortcut() -> KeyChord {
    KeyChord::new(&["Control", "Super"])
}

#[cfg(not(target_os = "macos"))]
pub fn default_handsfree_shortcut() -> KeyChord {
    KeyChord::new(&["Control", "Super", "Space"])
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DictationPreferences {
    pub hold_shortcut: KeyChord,
    pub handsfree_shortcut: KeyChord,
    pub fallback_shortcut: String,
    /// Set once, during migration from the old single-`shortcut` preferences shape, to
    /// the value the user had previously customized. Lets the settings UI explain why
    /// `fallback_shortcut` isn't the default the first time it's seen.
    pub migrated_from_legacy: Option<String>,
    /// Default dictation language, seeded into the runtime language preference at
    /// startup. `#[serde(default...)]` so existing stores (saved before this field
    /// existed) still deserialize on the first `from_value` attempt in
    /// `load_dictation_preferences`, instead of falling through to the legacy-migration
    /// path and losing the user's saved shortcuts.
    #[serde(default = "default_dictation_language")]
    pub default_language: String,
    /// Language codes offered as quick-switch chips in the HUD's globe picker, in
    /// addition to the always-present "auto" (Auto-detect) entry.
    #[serde(default)]
    pub quick_select_languages: Vec<String>,
}

impl Default for DictationPreferences {
    fn default() -> Self {
        Self {
            hold_shortcut: default_hold_shortcut(),
            handsfree_shortcut: default_handsfree_shortcut(),
            fallback_shortcut: DEFAULT_FALLBACK_SHORTCUT.to_string(),
            migrated_from_legacy: None,
            default_language: default_dictation_language(),
            quick_select_languages: Vec::new(),
        }
    }
}

/// Pre-two-stage preferences shape, kept only to detect and migrate legacy stores.
#[derive(Debug, Deserialize)]
struct LegacyDictationPreferences {
    shortcut: String,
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

    let Some(value) = store.get("preferences") else {
        return DictationPreferences::default();
    };

    match serde_json::from_value::<DictationPreferences>(value.clone()) {
        Ok(mut prefs) => {
            prefs.hold_shortcut.normalize();
            prefs.handsfree_shortcut.normalize();
            prefs
        }
        Err(_) => match serde_json::from_value::<LegacyDictationPreferences>(value.clone()) {
            Ok(legacy) => {
                info!(
                    "Dictation: migrating legacy shortcut '{}' into fallback_shortcut",
                    legacy.shortcut
                );
                let migrated = DictationPreferences {
                    fallback_shortcut: legacy.shortcut.clone(),
                    migrated_from_legacy: Some(legacy.shortcut),
                    ..DictationPreferences::default()
                };
                if let Err(e) = save_dictation_preferences(app, &migrated) {
                    warn!("Dictation: failed to persist migrated preferences: {}", e);
                }
                migrated
            }
            Err(e) => {
                warn!(
                    "Dictation: failed to deserialize preferences: {}, using defaults",
                    e
                );
                DictationPreferences::default()
            }
        },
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
    info!(
        "Dictation: saved preferences (hold={:?}, handsfree={:?}, fallback='{}')",
        prefs.hold_shortcut.keys, prefs.handsfree_shortcut.keys, prefs.fallback_shortcut
    );
    Ok(())
}
