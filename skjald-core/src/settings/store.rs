//! The app preferences file (`app_preferences.json` in the app data directory): a flat JSON object,
//! the file format `tauri-plugin-store` writes, so the Tauri app and a native host read the same
//! keys (`theme`, `remember_voices`, `apple_calendar_enabled`, `apple_calendar_overrides`, ...).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value};

pub const PREFERENCES_FILE: &str = "app_preferences.json";

pub const THEME_KEY: &str = "theme";
pub const REMEMBER_VOICES_KEY: &str = "remember_voices";
/// Whether model downloads wait for Wi-Fi (the Models page's switch; the native downloader reads it).
pub const MODELS_WIFI_ONLY_KEY: &str = "models_wifi_only";
pub const APPLE_CALENDAR_ENABLED_KEY: &str = "apple_calendar_enabled";
/// The person's explicit calendar choices, `{ [calendarIdentifier]: true | false }`.
pub const APPLE_CALENDAR_OVERRIDES_KEY: &str = "apple_calendar_overrides";

/// One writer at a time: a read-modify-write of the file must not interleave with another.
static WRITE: Mutex<()> = Mutex::new(());

fn path_in(dir: &Path) -> PathBuf {
    dir.join(PREFERENCES_FILE)
}

fn read_all(dir: &Path) -> Map<String, Value> {
    std::fs::read_to_string(path_in(dir))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

pub fn get(dir: &Path, key: &str) -> Option<Value> {
    read_all(dir).get(key).cloned()
}

pub fn set(dir: &Path, key: &str, value: Value) -> Result<(), String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read_all(dir);
    all.insert(key.to_string(), value);
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not save the preference: {e}"))?;
    let tmp = dir.join(format!("{PREFERENCES_FILE}.tmp"));
    let body = serde_json::to_string_pretty(&Value::Object(all)).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).map_err(|e| format!("Could not save the preference: {e}"))?;
    std::fs::rename(&tmp, path_in(dir)).map_err(|e| format!("Could not save the preference: {e}"))
}

// --- Theme -----------------------------------------------------------------------------------

/// Appearance: `"system"` follows the OS, `"dark"` (the design's default look) and `"light"` force one.
pub fn normalize_theme(value: &str) -> &'static str {
    match value {
        "light" => "light",
        "dark" => "dark",
        _ => "system",
    }
}

pub fn theme(dir: &Path) -> String {
    get(dir, THEME_KEY)
        .and_then(|v| v.as_str().map(|s| normalize_theme(s).to_string()))
        .unwrap_or_else(|| "system".to_string())
}

pub fn set_theme(dir: &Path, theme: &str) -> Result<String, String> {
    let theme = normalize_theme(theme).to_string();
    set(dir, THEME_KEY, Value::String(theme.clone()))?;
    Ok(theme)
}

// --- Voices ----------------------------------------------------------------------------------

/// Whether new voice prints are stored and old ones matched. On by default.
pub fn remember_voices(dir: &Path) -> bool {
    get(dir, REMEMBER_VOICES_KEY).and_then(|v| v.as_bool()).unwrap_or(true)
}

pub fn set_remember_voices(dir: &Path, on: bool) -> Result<(), String> {
    set(dir, REMEMBER_VOICES_KEY, Value::Bool(on))
}

// --- Model downloads -------------------------------------------------------------------------

/// Whether model downloads wait for Wi-Fi. On by default: a model is hundreds of megabytes to gigabytes.
pub fn models_wifi_only(dir: &Path) -> bool {
    get(dir, MODELS_WIFI_ONLY_KEY).and_then(|v| v.as_bool()).unwrap_or(true)
}

pub fn set_models_wifi_only(dir: &Path, on: bool) -> Result<(), String> {
    set(dir, MODELS_WIFI_ONLY_KEY, Value::Bool(on))
}

// --- Languages -------------------------------------------------------------------------------
// The web keeps these in localStorage (`summaryLanguageDefault`, `summaryLanguageRecents`,
// `primaryLanguage`); a native host has no webview, so they live in the preferences file.

pub const OUTCOME_LANGUAGE_KEY: &str = "summary_language_default";
pub const OUTCOME_LANGUAGE_RECENTS_KEY: &str = "summary_language_recents";
pub const SPOKEN_LANGUAGE_KEY: &str = "primary_language";

/// The language outcomes are written in: a code, or `None` (Auto: the transcript's own language).
pub fn outcome_language(dir: &Path) -> Option<String> {
    get(dir, OUTCOME_LANGUAGE_KEY).and_then(|v| v.as_str().map(str::to_string)).filter(|s| !s.is_empty())
}

pub fn set_outcome_language(dir: &Path, code: Option<&str>) -> Result<(), String> {
    match code.map(str::trim).filter(|c| !c.is_empty()) {
        Some(code) => set(dir, OUTCOME_LANGUAGE_KEY, Value::String(code.to_string())),
        None => set(dir, OUTCOME_LANGUAGE_KEY, Value::Null),
    }
}

/// The language people speak in meetings: `auto`, `da`, `en` or `de` (what the recording starts with).
pub fn spoken_language(dir: &Path) -> String {
    get(dir, SPOKEN_LANGUAGE_KEY)
        .and_then(|v| v.as_str().map(str::to_string))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "auto".to_string())
}

pub fn set_spoken_language(dir: &Path, language: &str) -> Result<(), String> {
    set(dir, SPOKEN_LANGUAGE_KEY, Value::String(language.to_string()))
}

// --- Dictionary ------------------------------------------------------------------------------

/// "Learn the words I correct": the `auto_add_to_dictionary` field of the `preferences` object
/// (the desktop's `AppPreferences`). On by default.
pub fn auto_add_to_dictionary(dir: &Path) -> bool {
    get(dir, "preferences")
        .and_then(|v| v.get("auto_add_to_dictionary").and_then(Value::as_bool))
        .unwrap_or(true)
}

pub fn set_auto_add_to_dictionary(dir: &Path, on: bool) -> Result<(), String> {
    let mut prefs = get(dir, "preferences").and_then(|v| v.as_object().cloned()).unwrap_or_default();
    prefs.insert("auto_add_to_dictionary".to_string(), Value::Bool(on));
    set(dir, "preferences", Value::Object(prefs))
}

// --- Recording screen: first-time cues -------------------------------------------------------

/// "Tap the wave to mark a moment" has been shown once; after that the hint stays away.
pub const RECORDING_MARK_HINT_SHOWN_KEY: &str = "recording_mark_hint_shown";
/// The day (`YYYY-MM-DD`, local) the recording screen last powered on with its CRT animation.
pub const RECORDING_POWER_ON_DAY_KEY: &str = "recording_power_on_day";

/// What the recording screen plays when it appears: the one-time coach mark over the wave, and
/// the CRT power-on, which plays on the first take of a day only (a fourth take in an afternoon
/// does not need the ceremony). Kept here, not in UserDefaults, so every device applies one rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordingIntro {
    pub show_mark_hint: bool,
    pub play_power_on: bool,
}

/// Today's key for `RECORDING_POWER_ON_DAY_KEY`, in the device's time zone.
pub fn local_day() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

pub fn recording_intro(dir: &Path, today: &str) -> RecordingIntro {
    let hint_shown = get(dir, RECORDING_MARK_HINT_SHOWN_KEY).and_then(|v| v.as_bool()).unwrap_or(false);
    let last_day = get(dir, RECORDING_POWER_ON_DAY_KEY).and_then(|v| v.as_str().map(str::to_string));
    RecordingIntro { show_mark_hint: !hint_shown, play_power_on: last_day.as_deref() != Some(today) }
}

/// The recording screen has appeared with its cues: the coach mark is done for good and the
/// power-on for today.
pub fn note_recording_intro_shown(dir: &Path, today: &str) -> Result<(), String> {
    set(dir, RECORDING_MARK_HINT_SHOWN_KEY, Value::Bool(true))?;
    set(dir, RECORDING_POWER_ON_DAY_KEY, Value::String(today.to_string()))
}

// --- Apple Calendar --------------------------------------------------------------------------

/// Whether the person has Skjald use the device's calendars. Absent means yes once the
/// permission is granted: granting it is the consent.
pub fn apple_calendar_enabled(dir: &Path) -> bool {
    get(dir, APPLE_CALENDAR_ENABLED_KEY).and_then(|v| v.as_bool()).unwrap_or(true)
}

pub fn set_apple_calendar_enabled(dir: &Path, on: bool) -> Result<(), String> {
    set(dir, APPLE_CALENDAR_ENABLED_KEY, Value::Bool(on))
}

pub fn apple_calendar_overrides(dir: &Path) -> HashMap<String, bool> {
    get(dir, APPLE_CALENDAR_OVERRIDES_KEY)
        .and_then(|v| v.as_object().cloned())
        .map(|map| map.into_iter().filter_map(|(id, v)| v.as_bool().map(|b| (id, b))).collect())
        .unwrap_or_default()
}

/// Records the person's explicit choice for one calendar. It always wins over the kind's default.
pub fn set_apple_calendar_included(dir: &Path, id: &str, included: bool) -> Result<(), String> {
    let mut map = get(dir, APPLE_CALENDAR_OVERRIDES_KEY).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    map.insert(id.to_string(), Value::Bool(included));
    set(dir, APPLE_CALENDAR_OVERRIDES_KEY, Value::Object(map))
}

/// Whether a calendar counts: the person's choice if they made one, else its kind's default
/// (subscribed and birthday calendars are off). Mirrors `src/lib/appleCalendars.ts` and the Swift
/// `CalendarSelection`.
pub fn calendar_included(kind: &str, explicit: Option<bool>) -> bool {
    explicit.unwrap_or(kind != "subscription" && kind != "birthday")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("skjald-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn unknown_themes_fall_back_to_system() {
        assert_eq!(normalize_theme("light"), "light");
        assert_eq!(normalize_theme("dark"), "dark");
        assert_eq!(normalize_theme("sepia"), "system");
        assert_eq!(normalize_theme(""), "system");
    }

    #[test]
    fn theme_and_voices_round_trip_and_keep_each_other() {
        let d = dir();
        assert_eq!(theme(&d), "system");
        assert!(remember_voices(&d));
        assert_eq!(set_theme(&d, "dark").unwrap(), "dark");
        set_remember_voices(&d, false).unwrap();
        assert_eq!(theme(&d), "dark");
        assert!(!remember_voices(&d));
        assert_eq!(set_theme(&d, "nonsense").unwrap(), "system");
    }

    #[test]
    fn model_downloads_wait_for_wifi_unless_told_otherwise() {
        let d = dir();
        assert!(models_wifi_only(&d));
        set_models_wifi_only(&d, false).unwrap();
        assert!(!models_wifi_only(&d));
        set_models_wifi_only(&d, true).unwrap();
        assert!(models_wifi_only(&d));
    }

    #[test]
    fn a_file_written_by_the_plugin_store_is_read() {
        let d = dir();
        std::fs::write(d.join(PREFERENCES_FILE), r#"{"preferences":{"launch_at_startup":false},"theme":"light"}"#).unwrap();
        assert_eq!(theme(&d), "light");
        set_remember_voices(&d, false).unwrap();
        // The other keys survive a write.
        let raw = std::fs::read_to_string(d.join(PREFERENCES_FILE)).unwrap();
        assert!(raw.contains("launch_at_startup"));
    }

    #[test]
    fn the_coach_mark_shows_once_and_the_power_on_once_a_day() {
        let d = dir();
        assert_eq!(recording_intro(&d, "2026-10-11"), RecordingIntro { show_mark_hint: true, play_power_on: true });
        note_recording_intro_shown(&d, "2026-10-11").unwrap();
        assert_eq!(recording_intro(&d, "2026-10-11"), RecordingIntro { show_mark_hint: false, play_power_on: false });
        assert_eq!(recording_intro(&d, "2026-10-12"), RecordingIntro { show_mark_hint: false, play_power_on: true });
        assert_eq!(local_day().len(), 10);
    }

    #[test]
    fn calendar_choices_win_over_the_kind() {
        let d = dir();
        assert!(apple_calendar_enabled(&d));
        assert!(calendar_included("local", None));
        assert!(!calendar_included("subscription", None));
        assert!(!calendar_included("birthday", None));
        assert!(calendar_included("subscription", Some(true)));
        assert!(!calendar_included("caldav", Some(false)));
        set_apple_calendar_included(&d, "a", true).unwrap();
        set_apple_calendar_included(&d, "b", false).unwrap();
        let o = apple_calendar_overrides(&d);
        assert_eq!(o.get("a"), Some(&true));
        assert_eq!(o.get("b"), Some(&false));
        set_apple_calendar_enabled(&d, false).unwrap();
        assert!(!apple_calendar_enabled(&d));
    }
}
