//! Where you record: which country's rule and announcement language apply.
//!
//! Settings > Recording > "Where you record" sets both the rule (must everyone
//! agree before anything is kept?) and the language of the announcement the
//! recording screen shows. The country is stored in `app_settings` under
//! `consent.region`; the rule and language follow from it through [`RULES`].
//!
//! OPEN QUESTION (design handoff): does consent *block* everywhere, or only where
//! the law requires it? Today only `strict` regions hold a recording back. That
//! decision is data: flip `strict` on a row of [`RULES`] (or add a row) and every
//! caller - the settings command, the frontend gate, the export - follows.

use serde::Serialize;
use sqlx::SqlitePool;
use tauri::State;

use crate::retention::{get_setting, set_setting};
use crate::state::AppState;

const REGION_KEY: &str = "consent.region";

/// Region used when nothing is stored and the OS gives no usable locale.
pub const DEFAULT_REGION: &str = "DK";

/// One country's rule. The wording itself lives in the frontend
/// (`lib/consentWording.ts`, legal copy); this table only says which language it
/// is in and whether everyone has to agree first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub region: &'static str,
    /// BCP 47 language of the announcement.
    pub language: &'static str,
    /// Everyone must agree before anything is kept (Germany, section 201 StGB).
    pub strict: bool,
}

/// The rule table. A region not listed here gets [`FALLBACK`].
pub const RULES: &[Rule] = &[
    Rule { region: "DK", language: "da", strict: false },
    Rule { region: "DE", language: "de", strict: true },
    Rule { region: "FR", language: "fr", strict: false },
];

/// Any other country: tell people (in English), never hold the recording back.
pub const FALLBACK: Rule = Rule { region: "", language: "en", strict: false };

/// The rule for `region` (case-insensitive), or the fallback for an unknown one.
pub fn rule_for(region: &str) -> Rule {
    RULES
        .iter()
        .find(|r| r.region.eq_ignore_ascii_case(region.trim()))
        .copied()
        .unwrap_or(FALLBACK)
}

/// A country code: exactly two ASCII letters, upper-cased. `None` for anything else.
pub fn normalize_region(region: &str) -> Option<String> {
    let r = region.trim();
    (r.len() == 2 && r.chars().all(|c| c.is_ascii_alphabetic())).then(|| r.to_ascii_uppercase())
}

/// The country out of a POSIX or BCP 47 locale tag: `de_DE.UTF-8` and `de-DE`
/// both give `DE`. `None` for `C`, `POSIX`, or a tag with no region.
pub fn region_from_locale(tag: &str) -> Option<String> {
    let tag = tag.split(['.', '@']).next().unwrap_or("");
    tag.split(['_', '-']).skip(1).find_map(normalize_region)
}

/// Best effort from the process environment. GUI apps on macOS and iOS usually
/// have none of these set, which is why the result is flagged `detected` and the
/// frontend, which sees the webview's own locale, may override it.
fn detect_region() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find_map(|v| region_from_locale(&v))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConsentSettings {
    pub region: String,
    /// Everyone must agree before anything is kept.
    pub strict: bool,
    /// Language of the announcement.
    pub language: String,
    /// `user` once a country has been chosen, else `detected`.
    pub source: String,
}

impl ConsentSettings {
    fn new(region: &str, source: &str) -> Self {
        let rule = rule_for(region);
        Self {
            region: region.to_string(),
            strict: rule.strict,
            language: rule.language.to_string(),
            source: source.to_string(),
        }
    }
}

pub async fn load_settings(pool: &SqlitePool) -> ConsentSettings {
    match get_setting(pool, REGION_KEY).await.and_then(|v| normalize_region(&v)) {
        Some(region) => ConsentSettings::new(&region, "user"),
        None => ConsentSettings::new(&detect_region().unwrap_or_else(|| DEFAULT_REGION.to_string()), "detected"),
    }
}

pub async fn store_region(pool: &SqlitePool, region: &str) -> Result<ConsentSettings, String> {
    let region = normalize_region(region).ok_or_else(|| format!("'{region}' is not a country code"))?;
    set_setting(pool, REGION_KEY, &region)
        .await
        .map_err(|e| format!("Failed to save where you record: {e}"))?;
    Ok(ConsentSettings::new(&region, "user"))
}

/// `{ region, strict, language, source: "user" | "detected" }`. With nothing stored
/// the region is a best guess from the OS locale (`detected`), else `DK`; the
/// frontend may replace it with its own detection.
#[tauri::command]
pub async fn api_get_consent_settings(state: State<'_, AppState>) -> Result<ConsentSettings, String> {
    Ok(load_settings(state.db_manager.pool()).await)
}

/// Settings › "Announce before recording". On by default, which is what the app did
/// before the setting existed: the consent screen is shown ahead of every recording.
pub const ANNOUNCE_KEY: &str = "announce_before_recording";

pub fn parse_announce(stored: Option<&str>) -> bool {
    !matches!(stored.map(str::trim), Some("false") | Some("0") | Some("off"))
}

pub async fn load_announce(pool: &SqlitePool) -> bool {
    parse_announce(get_setting(pool, ANNOUNCE_KEY).await.as_deref())
}

#[tauri::command]
pub async fn api_get_announce_before_recording(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(load_announce(state.db_manager.pool()).await)
}

#[tauri::command]
pub async fn api_set_announce_before_recording(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, String> {
    set_setting(state.db_manager.pool(), ANNOUNCE_KEY, if enabled { "true" } else { "false" })
        .await
        .map_err(|e| format!("Failed to save the announcement setting: {e}"))?;
    Ok(enabled)
}

#[tauri::command]
pub async fn api_set_consent_settings(
    state: State<'_, AppState>,
    region: String,
) -> Result<ConsentSettings, String> {
    store_region(state.db_manager.pool(), &region).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[test]
    fn announcing_is_on_unless_switched_off() {
        assert!(parse_announce(None));
        assert!(parse_announce(Some("true")));
        assert!(parse_announce(Some("garbage")));
        assert!(!parse_announce(Some("false")));
        assert!(!parse_announce(Some(" 0 ")));
    }

    #[test]
    fn only_germany_is_strict() {
        for r in RULES {
            assert_eq!(rule_for(r.region).strict, r.region == "DE", "{}", r.region);
        }
        assert!(rule_for("DE").strict);
        assert!(rule_for("de").strict, "case-insensitive");
    }

    #[test]
    fn announcement_language_follows_the_country() {
        assert_eq!(rule_for("DK").language, "da");
        assert_eq!(rule_for("DE").language, "de");
        assert_eq!(rule_for("FR").language, "fr");
    }

    #[test]
    fn an_unknown_country_is_english_and_not_strict() {
        assert_eq!(rule_for("SE"), FALLBACK);
        assert_eq!(rule_for(""), FALLBACK);
        assert_eq!(FALLBACK.language, "en");
        assert!(!FALLBACK.strict);
    }

    #[test]
    fn region_codes_are_normalised() {
        assert_eq!(normalize_region(" de "), Some("DE".into()));
        assert_eq!(normalize_region("Deu"), None);
        assert_eq!(normalize_region("D1"), None);
        assert_eq!(normalize_region(""), None);
    }

    #[test]
    fn regions_come_out_of_locale_tags() {
        assert_eq!(region_from_locale("de_DE.UTF-8"), Some("DE".into()));
        assert_eq!(region_from_locale("da-DK"), Some("DK".into()));
        assert_eq!(region_from_locale("fr_FR@euro"), Some("FR".into()));
        assert_eq!(region_from_locale("zh-Hans-CN"), Some("CN".into()));
        assert_eq!(region_from_locale("C"), None);
        assert_eq!(region_from_locale("POSIX"), None);
        assert_eq!(region_from_locale("en"), None);
    }

    #[tokio::test]
    async fn nothing_stored_is_detected_then_a_choice_is_the_users() {
        let pool = test_pool().await;
        let before = load_settings(&pool).await;
        assert_eq!(before.source, "detected");

        let set = store_region(&pool, "de").await.unwrap();
        assert_eq!(
            set,
            ConsentSettings { region: "DE".into(), strict: true, language: "de".into(), source: "user".into() }
        );
        assert_eq!(load_settings(&pool).await, set);

        let dk = store_region(&pool, "DK").await.unwrap();
        assert!(!dk.strict);
        assert_eq!(load_settings(&pool).await.language, "da");
    }

    #[tokio::test]
    async fn a_bad_country_is_refused_and_changes_nothing() {
        let pool = test_pool().await;
        store_region(&pool, "FR").await.unwrap();
        assert!(store_region(&pool, "Germany").await.is_err());
        assert_eq!(load_settings(&pool).await.region, "FR");
    }
}
