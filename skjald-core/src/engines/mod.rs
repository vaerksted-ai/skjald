//! The ONNX-based engines: Parakeet speech-to-text, speaker diarization and voice prints.
//!
//! Owned by the "engines-onnx" workstream. The inference halves moved here from the Tauri crate
//! (`parakeet_engine/model.rs`, `audio/diarization.rs`, `audio/voiceprint.rs`), which re-exports
//! them. They pull in native libraries (ONNX Runtime, sherpa-onnx), so they sit behind cargo
//! features and the core builds without them:
//!
//! * `parakeet`: [`parakeet::ParakeetEngine`], a [`crate::recording::Transcriber`] and an
//!   [`crate::importing::ImportEngine`]
//! * `hviske`: [`hviske::HviskeEngine`], Danish speech-to-text (the weights are licence-gated: no download)
//! * `diarization`: model download, offline clustering, [`voiceprint::enroll_speaker`]
//!
//! Always built: the audio decoder ([`audio16k`]), the voice-print arithmetic and everything in
//! [`diarization`] that works on a clustering rather than on audio, so the rules are tested
//! without a model.

pub mod audio16k;
pub mod confidence;
pub mod diarization;
pub mod hviske;
pub mod routing;
pub mod speaker_numbers;
#[cfg(feature = "parakeet")]
pub mod parakeet;
pub mod voiceprint;

use crate::host::Host;
use std::sync::{Arc, OnceLock};
use sqlx::SqlitePool;

/// Set by a host whose ONNX Runtime failed to initialise (the Windows build loads it
/// dynamically); the Parakeet model refuses to load and says why, instead of crashing.
static ONNX_RUNTIME_INIT_ERROR: OnceLock<String> = OnceLock::new();

pub fn record_onnx_runtime_failure(error: String) {
    let _ = ONNX_RUNTIME_INIT_ERROR.set(error);
}

pub fn ensure_onnx_runtime_available() -> anyhow::Result<()> {
    if let Some(error) = ONNX_RUNTIME_INIT_ERROR.get() {
        anyhow::bail!("{error}");
    }
    Ok(())
}

/// The speech-to-text engine the person chose, `(provider, model)`: `("parakeet", "...")`,
/// `("localWhisper", "...")` or `("hviske", "...")`. `None` before onboarding saved a choice.
pub async fn saved_transcript_choice(pool: &SqlitePool) -> Option<(String, String)> {
    sqlx::query_as("SELECT provider, model FROM transcript_settings WHERE id = '1'").fetch_optional(pool).await.ok().flatten()
}

/// Saves the person's speech-to-text choice (`transcript_settings`), the row `saved_transcript_choice`
/// reads and the processing record describes.
pub async fn save_transcript_choice(pool: &SqlitePool, provider: &str, model: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO transcript_settings (id, provider, model) VALUES ('1', ?, ?)
         ON CONFLICT(id) DO UPDATE SET provider = excluded.provider, model = excluded.model",
    )
    .bind(provider)
    .bind(model)
    .execute(pool)
    .await?;
    Ok(())
}

/// Where the engine that was chosen before hviske is kept, so switching hviske off goes back to it.
const BEFORE_HVISKE_KEY: &str = "speech_engine_before_hviske";

/// Remembers the saved choice, unless it is hviske itself, as the one to return to. Call before saving hviske.
pub async fn remember_choice_before_hviske(pool: &SqlitePool) {
    if let Some((provider, model)) = saved_transcript_choice(pool).await {
        if provider != hviske::PROVIDER_HVISKE {
            let _ = crate::settings::kv::set_setting(pool, BEFORE_HVISKE_KEY, &format!("{provider}|{model}")).await;
        }
    }
}

/// The engine to return to when hviske is switched off: the one remembered, else the default Parakeet model.
pub async fn choice_before_hviske(pool: &SqlitePool) -> (String, String) {
    crate::settings::kv::get_setting(pool, BEFORE_HVISKE_KEY)
        .await
        .and_then(|v| v.split_once('|').map(|(p, m)| (p.to_string(), m.to_string())))
        .filter(|(p, m)| !p.is_empty() && !m.is_empty() && p != hviske::PROVIDER_HVISKE)
        .unwrap_or_else(|| (crate::onboarding::speech::PROVIDER_PARAKEET.to_string(), crate::onboarding::config::DEFAULT_PARAKEET_MODEL.to_string()))
}

/// "Use hviske for Danish" (Settings > Language). On unless the person switched it off: installing the Danish model is the
/// request. It does not choose the engine for everything any more: Danish meetings use hviske, the others Whisper
/// (see [`routing`]).
pub async fn hviske_for_danish(pool: &SqlitePool) -> bool {
    crate::settings::kv::get_setting(pool, routing::HVISKE_FOR_DANISH_KEY).await.map(|v| v != "0").unwrap_or(true)
}

pub async fn set_hviske_for_danish(pool: &SqlitePool, on: bool) -> Result<(), sqlx::Error> {
    crate::settings::kv::set_setting(pool, routing::HVISKE_FOR_DANISH_KEY, if on { "1" } else { "0" }).await
}

/// The routing preferences as stored: Parakeet when it is the chosen engine, the hviske switch, and whether the person
/// has ever used hviske (the setting was written: by the switch, or by [`migrate_legacy_hviske_choice`]).
pub async fn routing_preferences(pool: &SqlitePool) -> routing::Preferences {
    let saved = saved_transcript_choice(pool).await;
    routing::Preferences {
        parakeet_chosen: saved.as_ref().is_some_and(|(p, _)| p == crate::onboarding::speech::PROVIDER_PARAKEET),
        hviske_for_danish: hviske_for_danish(pool).await,
        hviske_expected: crate::settings::kv::get_setting(pool, routing::HVISKE_FOR_DANISH_KEY).await.is_some(),
    }
}

/// The Whisper model a phone that had chosen hviske falls back to for the other languages: what onboarding recommends
/// for a Danish phone.
const FALLBACK_WHISPER_MODEL: &str = "large-v3-turbo-q5_0";

/// Before routing, hviske was *the* engine (`transcript_settings.provider == "hviske"`) and read Danish only. Now the
/// engine is Whisper (or Parakeet) and hviske is a switch on top of it. A device that still says hviske is moved over once:
/// the engine it had before hviske comes back when that was Whisper, else Whisper with the recommended model, and the
/// switch is written on. Returns whether anything changed. Idempotent.
pub async fn migrate_legacy_hviske_choice(pool: &SqlitePool) -> bool {
    let Some((provider, _)) = saved_transcript_choice(pool).await else { return false };
    if provider != hviske::PROVIDER_HVISKE {
        return false;
    }
    let (before_provider, before_model) = choice_before_hviske(pool).await;
    let (provider, model) = if before_provider == crate::onboarding::speech::PROVIDER_WHISPER {
        (before_provider, before_model)
    } else {
        (crate::onboarding::speech::PROVIDER_WHISPER.to_string(), FALLBACK_WHISPER_MODEL.to_string())
    };
    if save_transcript_choice(pool, &provider, &model).await.is_err() {
        return false;
    }
    let _ = set_hviske_for_danish(pool, true).await;
    true
}

/// Called by the recording engine after Stop has saved a take, and by the importer after an audio
/// import has saved its session: starts the post-processing the ONNX engines do (speaker
/// diarization) in the background and returns at once. A no-op in a build without them.
pub fn after_session_saved(host: Arc<dyn Host>, pool: SqlitePool, meeting_id: &str) {
    diarization::spawn_after_save(host, pool, meeting_id.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn the_saved_choice_is_read_back_and_absent_before_onboarding() {
        let pool = test_pool().await;
        assert_eq!(saved_transcript_choice(&pool).await, None);
        sqlx::query("INSERT INTO transcript_settings (id, provider, model) VALUES ('1', 'parakeet', 'parakeet-tdt-0.6b-v3-int8')")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            saved_transcript_choice(&pool).await,
            Some(("parakeet".to_string(), "parakeet-tdt-0.6b-v3-int8".to_string()))
        );
    }

    #[tokio::test]
    async fn saving_a_choice_writes_and_then_replaces_the_one_row() {
        let pool = test_pool().await;
        save_transcript_choice(&pool, "hviske", "hviske-v5-tiny").await.unwrap();
        assert_eq!(saved_transcript_choice(&pool).await, Some(("hviske".to_string(), "hviske-v5-tiny".to_string())));
        save_transcript_choice(&pool, "localWhisper", "base").await.unwrap();
        assert_eq!(saved_transcript_choice(&pool).await, Some(("localWhisper".to_string(), "base".to_string())));
    }

    #[tokio::test]
    async fn switching_hviske_off_returns_to_the_engine_that_was_chosen_before() {
        let pool = test_pool().await;
        // Nothing chosen yet: the default Parakeet model.
        assert_eq!(choice_before_hviske(&pool).await, ("parakeet".to_string(), crate::onboarding::config::DEFAULT_PARAKEET_MODEL.to_string()));

        save_transcript_choice(&pool, "localWhisper", "small").await.unwrap();
        remember_choice_before_hviske(&pool).await;
        save_transcript_choice(&pool, "hviske", "hviske-v5-tiny").await.unwrap();
        assert_eq!(choice_before_hviske(&pool).await, ("localWhisper".to_string(), "small".to_string()));

        // Choosing hviske again while it is already chosen must not remember hviske as the way back.
        remember_choice_before_hviske(&pool).await;
        assert_eq!(choice_before_hviske(&pool).await, ("localWhisper".to_string(), "small".to_string()));
    }

    #[tokio::test]
    async fn hviske_for_danish_is_on_until_switched_off() {
        let pool = test_pool().await;
        assert!(hviske_for_danish(&pool).await);
        assert!(!routing_preferences(&pool).await.hviske_expected, "never used: no note about a model that was never there");
        set_hviske_for_danish(&pool, false).await.unwrap();
        assert!(!hviske_for_danish(&pool).await);
        set_hviske_for_danish(&pool, true).await.unwrap();
        let prefs = routing_preferences(&pool).await;
        assert!(prefs.hviske_for_danish && prefs.hviske_expected && !prefs.parakeet_chosen);
        save_transcript_choice(&pool, "parakeet", "m").await.unwrap();
        assert!(routing_preferences(&pool).await.parakeet_chosen);
    }

    #[tokio::test]
    async fn a_device_that_chose_hviske_before_routing_is_moved_to_whisper_plus_the_switch() {
        let pool = test_pool().await;
        assert!(!migrate_legacy_hviske_choice(&pool).await, "nothing saved");
        // Had Whisper small before hviske: that comes back.
        save_transcript_choice(&pool, "localWhisper", "small-q5_1").await.unwrap();
        remember_choice_before_hviske(&pool).await;
        save_transcript_choice(&pool, "hviske", "hviske-v5-tiny").await.unwrap();
        assert!(migrate_legacy_hviske_choice(&pool).await);
        assert_eq!(saved_transcript_choice(&pool).await, Some(("localWhisper".into(), "small-q5_1".into())));
        assert!(routing_preferences(&pool).await.hviske_expected);
        assert!(!migrate_legacy_hviske_choice(&pool).await, "once");
        // Had Parakeet (or nothing) before: Parakeet would override the routing, so Whisper with the Danish-phone model.
        let pool = test_pool().await;
        save_transcript_choice(&pool, "hviske", "hviske-v5-tiny").await.unwrap();
        assert!(migrate_legacy_hviske_choice(&pool).await);
        assert_eq!(saved_transcript_choice(&pool).await, Some(("localWhisper".into(), "large-v3-turbo-q5_0".into())));
        assert!(!routing_preferences(&pool).await.parakeet_chosen);
        assert!(hviske_for_danish(&pool).await);
    }

    #[test]
    fn a_host_that_failed_to_start_onnx_runtime_blocks_the_model_with_its_reason() {
        // The cell is process-wide and set once; this is the only test that sets it.
        assert!(ensure_onnx_runtime_available().is_ok());
        record_onnx_runtime_failure("onnxruntime.dll missing".to_string());
        assert_eq!(ensure_onnx_runtime_available().unwrap_err().to_string(), "onnxruntime.dll missing");
    }
}
