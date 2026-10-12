//! The processing record: the facts a record of processing asks for, read from
//! what this device is actually configured to do, not written by hand.

use crate::database::repositories::webhook::WebhooksRepository;
use crate::settings::retention::{self, Period};
use serde::Serialize;
use sqlx::SqlitePool;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionInfo {
    /// "Whisper", "Parakeet", or the provider's own name for a cloud one.
    pub engine: String,
    /// The provider key as stored ("localWhisper", "parakeet", "hviske", "deepgram", …).
    pub provider: String,
    pub model: String,
    /// False when audio is sent to a cloud transcription service.
    pub on_device: bool,
    /// For one meeting: the engines that read it, as provider keys in order of first use. Empty for the device-wide
    /// record and for a meeting from before this was stored.
    #[serde(default)]
    pub engines: Vec<String>,
    /// For one meeting: the language it was read in ("da", or "da,en" for auto-detect that heard both).
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeInfo {
    /// The provider key as stored ("builtin-ai", "ollama", "claude", …); empty when none is set up.
    pub provider: String,
    pub model: String,
    /// The built-in model, or a server on this same machine (Ollama on localhost).
    pub on_device: bool,
    /// The transcript is the model's input, so it leaves the device exactly when the model is not on it.
    pub sends_transcript_off_device: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetentionInfo {
    pub audio: Period,
    pub text: Period,
    pub delete_audio_after_outcome: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DestinationInfo {
    pub name: String,
    pub host: String,
    /// Whether the transcript goes along with the outcome.
    pub sends_transcript: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingRecord {
    /// The hardware identifier ("iPad13,4", "Mac14,2").
    pub device: String,
    /// "iPhone" | "iPad" | "Mac" | "computer".
    pub device_kind: String,
    pub transcription: TranscriptionInfo,
    pub outcome: OutcomeInfo,
    pub retention: RetentionInfo,
    /// Enabled destinations, where outcomes can be sent.
    pub destinations: Vec<DestinationInfo>,
    /// Whether application data is encrypted at rest, verified. `true` only
    /// when this device can be shown to encrypt the volume the data lives on
    /// (FileVault on a Mac); `false` when it can be shown not to; `null` when
    /// it cannot be determined (iPhone and iPad: the system encrypts app
    /// storage, but whether a passcode protects the key cannot be read from
    /// here). Skjald itself adds no encryption: see `app_level_encryption`.
    pub encrypted_at_rest: Option<bool>,
    /// What `encrypted_at_rest` rests on: "fileVault" (Mac), "dataProtection" (iPhone and iPad:
    /// a passcode is set and the app's files were verified to carry iOS Data Protection class
    /// `completeUntilFirstUserAuthentication`), "passcode" (iPhone and iPad with no passcode:
    /// `encrypted_at_rest` is false), or null when unknown.
    pub encrypted_at_rest_by: Option<String>,
    /// iPhone and iPad only: whether a passcode is set (`null` elsewhere or when iOS cannot say).
    /// Without one iOS cannot protect the data key, so nothing is encrypted in a useful sense.
    pub passcode_set: Option<bool>,
    /// Always false: the database and the recordings are ordinary files. Skjald
    /// has no encryption of its own; any at-rest protection is the system's.
    pub app_level_encryption: bool,
    /// Countries whose consent wording was used in a saved session.
    pub consent_regions_used: Vec<String>,
    /// Where the audio is processed: "device" or "cloud". What happens, not what was chosen,
    /// so it is "device" while cloud processing has no backend (`cloud_processing::effective`).
    pub process_on: String,
}

/// The host of an endpoint given with or without a scheme.
pub fn host_of(endpoint: &str) -> Option<String> {
    let endpoint = endpoint.trim();
    if endpoint.is_empty() {
        return None;
    }
    let with_scheme = if endpoint.contains("://") { endpoint.to_string() } else { format!("http://{endpoint}") };
    url::Url::parse(&with_scheme).ok().and_then(|u| u.host_str().map(str::to_string))
}

/// A host that is this machine.
pub fn is_local_host(host: &str) -> bool {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']').to_lowercase();
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn is_local_endpoint(endpoint: Option<&str>, default_local: bool) -> bool {
    match endpoint.map(str::trim).filter(|e| !e.is_empty()) {
        None => default_local,
        Some(e) => host_of(e).is_some_and(|h| is_local_host(&h)),
    }
}

fn engine_label(provider: &str) -> String {
    match provider {
        "localWhisper" => "Whisper".to_string(),
        "parakeet" => "Parakeet".to_string(),
        "hviske" => "hviske (Danish)".to_string(),
        "elevenLabs" => "ElevenLabs".to_string(),
        "deepgram" => "Deepgram".to_string(),
        "groq" => "Groq".to_string(),
        "openai" => "OpenAI".to_string(),
        other => other.to_string(),
    }
}

/// Facts from OS probes, passed in so the record can be built (and tested)
/// without them.
pub struct HostFacts {
    pub device: String,
    pub device_kind: String,
    /// See [`ProcessingRecord::encrypted_at_rest`].
    pub disk_encrypted: Option<bool>,
    pub disk_encrypted_by: Option<String>,
    /// iOS: whether a passcode is set; `None` where not asked or not answered.
    pub passcode_set: Option<bool>,
    /// iOS: whether every file under the app's data directories was read back with Data
    /// Protection class `completeUntilFirstUserAuthentication`; `None` where not checked.
    pub data_protection_verified: Option<bool>,
}

/// What may honestly be said about encryption at rest, and what it rests on. The claim is made
/// only when it was shown: FileVault on, or (iOS) a passcode set *and* the files read back with
/// the protection class. A device with no passcode is shown *not* to protect; anything else is
/// unknown, which the UI says nothing about.
pub fn at_rest_claim(host: &HostFacts) -> (Option<bool>, Option<String>) {
    if host.passcode_set == Some(false) {
        return (Some(false), Some("passcode".to_string()));
    }
    if host.disk_encrypted.is_some() {
        return (host.disk_encrypted, host.disk_encrypted_by.clone());
    }
    if host.passcode_set == Some(true) && host.data_protection_verified == Some(true) {
        return (Some(true), Some("dataProtection".to_string()));
    }
    (None, None)
}

/// The model the transcript is read by when none is stored: what a fresh install uses.
pub const DEFAULT_PARAKEET_MODEL: &str = "parakeet-tdt-0.6b-v3-int8";

/// `(provider, model)` of the stored transcription engine.
async fn transcript_config(pool: &SqlitePool) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT provider, model FROM transcript_settings LIMIT 1").fetch_optional(pool).await
}

struct ModelConfig {
    provider: String,
    model: String,
    ollama_endpoint: Option<String>,
}

async fn model_config(pool: &SqlitePool) -> Result<Option<ModelConfig>, sqlx::Error> {
    let row: Option<(String, String, Option<String>)> =
        sqlx::query_as("SELECT provider, model, ollamaEndpoint FROM settings LIMIT 1").fetch_optional(pool).await?;
    Ok(row.map(|(provider, model, ollama_endpoint)| ModelConfig { provider, model, ollama_endpoint }))
}

async fn custom_openai_config(pool: &SqlitePool) -> Result<Option<crate::custom_openai::CustomOpenAIConfig>, sqlx::Error> {
    let json: Option<(Option<String>,)> =
        sqlx::query_as("SELECT customOpenAIConfig FROM settings WHERE id = '1' LIMIT 1").fetch_optional(pool).await?;
    match json.and_then(|(j,)| j) {
        Some(json) => serde_json::from_str(&json)
            .map(Some)
            .map_err(|e| sqlx::Error::Protocol(format!("Invalid JSON in customOpenAIConfig: {e}"))),
        None => Ok(None),
    }
}

pub async fn build_record(pool: &SqlitePool, host: HostFacts) -> Result<ProcessingRecord, String> {
    let db = |what: &'static str| move |e: sqlx::Error| format!("Failed to load {what}: {e}");

    let transcript = transcript_config(pool).await.map_err(db("the transcription setting"))?;
    let (t_provider, t_model) = match transcript {
        Some((provider, model)) if !provider.trim().is_empty() => (provider, model),
        _ => ("parakeet".to_string(), DEFAULT_PARAKEET_MODEL.to_string()),
    };
    let transcription = TranscriptionInfo {
        engine: engine_label(&t_provider),
        on_device: matches!(t_provider.as_str(), "localWhisper" | "parakeet" | "hviske"),
        provider: t_provider,
        model: t_model,
        engines: Vec::new(),
        language: None,
    };

    let setting = model_config(pool).await.map_err(db("the outcome model setting"))?;
    let outcome = match setting {
        None => OutcomeInfo { provider: String::new(), model: String::new(), on_device: true, sends_transcript_off_device: false },
        Some(s) => {
            let provider = s.provider.trim().to_string();
            let (model, on_device) = match provider.to_lowercase().as_str() {
                "builtin-ai" | "local-llama" | "localllama" => (s.model.clone(), true),
                "ollama" => (s.model.clone(), is_local_endpoint(s.ollama_endpoint.as_deref(), true)),
                "custom-openai" => {
                    let custom = custom_openai_config(pool).await.map_err(db("the custom endpoint"))?;
                    match custom {
                        Some(c) => (if c.model.is_empty() { s.model.clone() } else { c.model }, is_local_endpoint(Some(&c.endpoint), false)),
                        None => (s.model.clone(), false),
                    }
                }
                _ => (s.model.clone(), false),
            };
            OutcomeInfo { provider, model, on_device, sends_transcript_off_device: !on_device }
        }
    };

    // With Skjald Cloud the audio goes to the service, which transcribes it and writes the
    // outcome: whatever the local settings say, neither happens on this device.
    let process_on = crate::cloud::processing::effective(pool).await;
    let (transcription, outcome) = if process_on == crate::cloud::processing::ProcessOn::Cloud {
        (
            TranscriptionInfo { on_device: false, ..transcription },
            OutcomeInfo { on_device: false, sends_transcript_off_device: true, ..outcome },
        )
    } else {
        (transcription, outcome)
    };

    let retention = retention::load_settings(pool).await;

    let destinations = WebhooksRepository::list(pool)
        .await
        .map_err(db("destinations"))?
        .into_iter()
        .filter(|w| w.enabled)
        .map(|w| {
            let host = host_of(&w.url).unwrap_or_else(|| w.url.clone());
            DestinationInfo {
                name: w.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| host.clone()),
                sends_transcript: w.send_transcript(),
                host,
            }
        })
        .collect();

    let regions: Vec<(String,)> = sqlx::query_as("SELECT DISTINCT region FROM meeting_consent WHERE region != '' ORDER BY region")
        .fetch_all(pool)
        .await
        .map_err(db("consent regions"))?;

    let (encrypted_at_rest, encrypted_at_rest_by) = at_rest_claim(&host);
    Ok(ProcessingRecord {
        device: host.device,
        device_kind: host.device_kind,
        transcription,
        outcome,
        retention: RetentionInfo {
            audio: retention.audio,
            text: retention.text,
            delete_audio_after_outcome: retention.delete_audio_after_outcome,
        },
        destinations,
        encrypted_at_rest,
        encrypted_at_rest_by,
        passcode_set: host.passcode_set,
        app_level_encryption: false,
        consent_regions_used: regions.into_iter().map(|(r,)| r).collect(),
        process_on: process_on.as_str().to_string(),
    })
}

/// The record for one meeting: the device-wide facts, with the transcription naming the engine(s) and language that
/// actually read this meeting (`meetings.transcription_engines`, `transcription_language`). A meeting from before they
/// were stored, or one that is not found, gets the device-wide record unchanged.
pub async fn build_record_for_meeting(pool: &SqlitePool, host: HostFacts, meeting_id: &str) -> Result<ProcessingRecord, String> {
    let mut record = build_record(pool, host).await?;
    let row: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT transcription_engines, transcription_language FROM meetings WHERE id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("Failed to load the meeting's engine: {e}"))?;
    if let Some((Some(engines), language)) = row {
        apply_meeting_engines(&mut record.transcription, &engines, language);
    }
    Ok(record)
}

/// Names the engines that read a meeting. Cloud transcription (not on the device) is left as the device-wide record says.
pub fn apply_meeting_engines(transcription: &mut TranscriptionInfo, engines: &str, language: Option<String>) {
    let keys: Vec<String> = engines.split(',').map(str::trim).filter(|e| !e.is_empty()).map(str::to_string).collect();
    if keys.is_empty() || !transcription.on_device {
        return;
    }
    let previous_provider = transcription.provider.clone();
    let previous_model = std::mem::take(&mut transcription.model);
    transcription.engine = keys.iter().map(|k| engine_label(k)).collect::<Vec<_>>().join(" + ");
    // One engine: its model, when we know it. Several: the model is per engine, so none is named.
    transcription.model = match keys.as_slice() {
        [only] if *only == previous_provider => previous_model,
        [only] if only == crate::engines::hviske::PROVIDER_HVISKE => crate::engines::hviske::DEFAULT_HVISKE_MODEL.to_string(),
        _ => String::new(),
    };
    transcription.provider = keys.join(",");
    transcription.engines = keys;
    transcription.language = language;
}

/// FileVault on a Mac: `Some(true)` / `Some(false)` when `fdesetup` answers,
/// `None` when it cannot be asked.
#[cfg(target_os = "macos")]
fn probe_disk_encryption() -> (Option<bool>, Option<String>) {
    match std::process::Command::new("/usr/bin/fdesetup").arg("isactive").output() {
        Ok(out) => match String::from_utf8_lossy(&out.stdout).trim() {
            "true" => (Some(true), Some("fileVault".to_string())),
            "false" => (Some(false), Some("fileVault".to_string())),
            _ => (None, None),
        },
        Err(_) => (None, None),
    }
}

/// Not probed here: iPhone and iPad are answered by `data_protection` (passcode and Data
/// Protection class), other platforms are not probed.
#[cfg(not(target_os = "macos"))]
fn probe_disk_encryption() -> (Option<bool>, Option<String>) {
    (None, None)
}

fn device_kind(model: &str) -> String {
    let m = model.to_lowercase();
    if m.starts_with("iphone") || m.starts_with("ipod") {
        "iPhone".to_string()
    } else if m.starts_with("ipad") {
        "iPad".to_string()
    } else if cfg!(target_os = "macos") {
        "Mac".to_string()
    } else {
        "computer".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::recording_extras::{ConsentRecord, RecordingExtras, RecordingExtrasRepository};
    use crate::test_support::test_pool;

    fn host() -> HostFacts {
        HostFacts {
            device: "Mac14,2".into(),
            device_kind: "Mac".into(),
            disk_encrypted: Some(true),
            disk_encrypted_by: Some("fileVault".into()),
            passcode_set: None,
            data_protection_verified: None,
        }
    }

    fn phone(passcode_set: Option<bool>, verified: Option<bool>) -> HostFacts {
        HostFacts {
            device: "iPhone15,2".into(),
            device_kind: "iPhone".into(),
            disk_encrypted: None,
            disk_encrypted_by: None,
            passcode_set,
            data_protection_verified: verified,
        }
    }

    #[test]
    fn the_claim_is_made_only_when_it_was_shown() {
        let claim = |h: &HostFacts| {
            let (v, by) = at_rest_claim(h);
            (v, by.as_deref().map(str::to_string))
        };
        // Passcode set and the class read back: claimed.
        assert_eq!(claim(&phone(Some(true), Some(true))), (Some(true), Some("dataProtection".into())));
        // Passcode set but the class was not verified (failed, Simulator, not yet run): unknown.
        assert_eq!(claim(&phone(Some(true), Some(false))), (None, None));
        assert_eq!(claim(&phone(Some(true), None)), (None, None));
        // iOS could not say whether there is a passcode: unknown, whatever the class says.
        assert_eq!(claim(&phone(None, Some(true))), (None, None));
        // No passcode: shown not to protect, even if the class reads back.
        assert_eq!(claim(&phone(Some(false), Some(true))), (Some(false), Some("passcode".into())));
        // Mac: FileVault as before; a Mac asks no passcode question.
        assert_eq!(claim(&host()), (Some(true), Some("fileVault".into())));
        let mut off = host();
        off.disk_encrypted = Some(false);
        assert_eq!(claim(&off), (Some(false), Some("fileVault".into())));
        let mut unknown = host();
        unknown.disk_encrypted = None;
        unknown.disk_encrypted_by = None;
        assert_eq!(claim(&unknown), (None, None));
    }

    #[tokio::test]
    async fn the_record_carries_the_claim() {
        let pool = test_pool().await;
        let r = build_record(&pool, phone(Some(false), Some(true))).await.unwrap();
        assert_eq!((r.encrypted_at_rest, r.passcode_set), (Some(false), Some(false)));
        let r = build_record(&pool, phone(Some(true), Some(true))).await.unwrap();
        assert_eq!(r.encrypted_at_rest_by.as_deref(), Some("dataProtection"));
        assert!(!r.app_level_encryption);
    }

    #[test]
    fn hosts() {
        assert_eq!(host_of("http://localhost:11434").as_deref(), Some("localhost"));
        assert_eq!(host_of("localhost:11434").as_deref(), Some("localhost"));
        assert_eq!(host_of("https://hooks.maskin.ai/x").as_deref(), Some("hooks.maskin.ai"));
        assert_eq!(host_of("").as_deref(), None);
        for local in ["localhost", "LOCALHOST", "127.0.0.1", "127.1.2.3", "[::1]", "::1", "x.localhost"] {
            assert!(is_local_host(local), "{local}");
        }
        for remote in ["192.168.1.5", "example.com", "localhost.evil.com", "0.0.0.0"] {
            assert!(!is_local_host(remote), "{remote}");
        }
    }

    #[test]
    fn device_kinds() {
        assert_eq!(device_kind("iPhone15,2"), "iPhone");
        assert_eq!(device_kind("iPad13,4"), "iPad");
    }

    #[tokio::test]
    async fn with_cloud_neither_transcription_nor_the_outcome_is_on_device() {
        let pool = test_pool().await;
        // Chosen but not connected: still the device.
        crate::settings::kv::set_setting(&pool, crate::cloud::processing::PROCESS_ON_KEY, "cloud").await.unwrap();
        let r = build_record(&pool, host()).await.unwrap();
        assert_eq!(r.process_on, "device");
        assert!(r.transcription.on_device);
        // Connected: the audio and the transcript go to the service.
        crate::settings::kv::set_setting(&pool, crate::cloud::run::URL_KEY, "https://cloud.example").await.unwrap();
        crate::settings::kv::set_setting(&pool, crate::cloud::run::TOKEN_KEY, "tok").await.unwrap();
        let r = build_record(&pool, host()).await.unwrap();
        assert_eq!(r.process_on, "cloud");
        assert!(!r.transcription.on_device);
        assert!(!r.outcome.on_device && r.outcome.sends_transcript_off_device);
    }

    #[tokio::test]
    async fn a_fresh_device_is_on_device_with_parakeet() {
        let pool = test_pool().await;
        let r = build_record(&pool, host()).await.unwrap();
        assert_eq!(r.transcription.engine, "Parakeet");
        assert!(r.transcription.on_device);
        assert_eq!(r.outcome.provider, "");
        assert!(!r.outcome.sends_transcript_off_device);
        assert_eq!(r.retention.audio, Period::Keep);
        assert!(r.destinations.is_empty());
        assert!(r.consent_regions_used.is_empty());
        assert!(!r.app_level_encryption);
        assert_eq!(r.encrypted_at_rest, Some(true));
    }

    #[tokio::test]
    async fn hviske_is_a_named_on_device_engine() {
        let pool = test_pool().await;
        save_transcript(&pool, "hviske", "hviske-v5-tiny").await;
        let r = build_record(&pool, host()).await.unwrap();
        assert_eq!(r.transcription.engine, "hviske (Danish)");
        assert_eq!(r.transcription.model, "hviske-v5-tiny");
        assert!(r.transcription.on_device, "hviske runs on the device: the record must not say audio leaves it");
    }

    async fn seed_meeting(pool: &SqlitePool, id: &str, engines: Option<&str>, language: Option<&str>) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, transcription_engines, transcription_language) VALUES (?, 'M', 'now', 'now', ?, ?)")
            .bind(id)
            .bind(engines)
            .bind(language)
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_meeting_names_the_engines_and_language_that_read_it() {
        let pool = test_pool().await;
        save_transcript(&pool, "localWhisper", "large-v3-turbo-q5_0").await;
        seed_meeting(&pool, "both", Some("localWhisper,hviske"), Some("en,da")).await;
        seed_meeting(&pool, "danish", Some("hviske"), Some("da")).await;
        seed_meeting(&pool, "english", Some("localWhisper"), Some("en")).await;
        seed_meeting(&pool, "before", None, None).await;

        // The device-wide record is the one setting; it carries no per-meeting fields.
        let device = build_record(&pool, host()).await.unwrap();
        assert_eq!((device.transcription.engine.as_str(), device.transcription.model.as_str()), ("Whisper", "large-v3-turbo-q5_0"));
        assert!(device.transcription.engines.is_empty() && device.transcription.language.is_none());

        let both = build_record_for_meeting(&pool, host(), "both").await.unwrap().transcription;
        assert_eq!(both.engine, "Whisper + hviske (Danish)");
        assert_eq!((both.provider.as_str(), both.model.as_str()), ("localWhisper,hviske", ""), "several engines: no single model");
        assert_eq!(both.engines, vec!["localWhisper".to_string(), "hviske".to_string()]);
        assert_eq!(both.language.as_deref(), Some("en,da"));
        assert!(both.on_device);

        let danish = build_record_for_meeting(&pool, host(), "danish").await.unwrap().transcription;
        assert_eq!((danish.engine.as_str(), danish.model.as_str(), danish.provider.as_str()), ("hviske (Danish)", "hviske-v5-tiny", "hviske"));
        assert_eq!(danish.language.as_deref(), Some("da"));

        let english = build_record_for_meeting(&pool, host(), "english").await.unwrap().transcription;
        assert_eq!((english.engine.as_str(), english.model.as_str()), ("Whisper", "large-v3-turbo-q5_0"), "the model of the engine that is chosen");

        // A meeting from before the column, and one that does not exist, get the device-wide record.
        for id in ["before", "nothing"] {
            let t = build_record_for_meeting(&pool, host(), id).await.unwrap().transcription;
            assert_eq!(t, device.transcription, "{id}");
        }
    }

    #[tokio::test]
    async fn a_cloud_processed_meeting_is_not_described_as_read_on_the_device() {
        let pool = test_pool().await;
        save_transcript(&pool, "localWhisper", "small").await;
        seed_meeting(&pool, "m", Some("hviske"), Some("da")).await;
        crate::settings::kv::set_setting(&pool, crate::cloud::processing::PROCESS_ON_KEY, "cloud").await.unwrap();
        crate::settings::kv::set_setting(&pool, crate::cloud::run::URL_KEY, "https://cloud.example").await.unwrap();
        crate::settings::kv::set_setting(&pool, crate::cloud::run::TOKEN_KEY, "tok").await.unwrap();
        let r = build_record_for_meeting(&pool, host(), "m").await.unwrap();
        assert_eq!(r.process_on, "cloud");
        assert!(!r.transcription.on_device);
        assert!(r.transcription.engines.is_empty(), "the audio went to the service, whatever the device engine was");
    }

    async fn set_model(pool: &SqlitePool, provider: &str, model: &str, endpoint: Option<&str>) {
        sqlx::query(
            "INSERT INTO settings (id, provider, model, whisperModel, ollamaEndpoint) VALUES ('1', ?, ?, 'large-v3', ?)
             ON CONFLICT(id) DO UPDATE SET provider = excluded.provider, model = excluded.model,
                 whisperModel = excluded.whisperModel, ollamaEndpoint = excluded.ollamaEndpoint",
        )
        .bind(provider)
        .bind(model)
        .bind(endpoint)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn save_transcript(pool: &SqlitePool, provider: &str, model: &str) {
        sqlx::query(
            "INSERT INTO transcript_settings (id, provider, model) VALUES ('1', ?, ?)
             ON CONFLICT(id) DO UPDATE SET provider = excluded.provider, model = excluded.model",
        )
        .bind(provider)
        .bind(model)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn outcome_is_on_device_only_for_builtin_and_local_ollama() {
        let pool = test_pool().await;
        for (provider, endpoint, on_device) in [
            ("builtin-ai", None, true),
            ("ollama", None, true),
            ("ollama", Some("http://localhost:11434"), true),
            ("ollama", Some("http://127.0.0.1:11434"), true),
            ("ollama", Some("http://192.168.1.20:11434"), false),
            ("ollama", Some("https://ollama.example.com"), false),
            ("claude", None, false),
            ("openai", None, false),
            ("groq", None, false),
        ] {
            set_model(&pool, provider, "m", endpoint).await;
            let r = build_record(&pool, host()).await.unwrap();
            assert_eq!(r.outcome.on_device, on_device, "{provider} {endpoint:?}");
            assert_eq!(r.outcome.sends_transcript_off_device, !on_device, "{provider} {endpoint:?}");
            assert_eq!(r.outcome.provider, provider);
        }
    }

    #[tokio::test]
    async fn cloud_transcription_is_not_on_device() {
        let pool = test_pool().await;
        save_transcript(&pool, "deepgram", "nova-2").await;
        let t = build_record(&pool, host()).await.unwrap().transcription;
        assert_eq!((t.engine.as_str(), t.model.as_str(), t.on_device), ("Deepgram", "nova-2", false));
        save_transcript(&pool, "localWhisper", "large-v3").await;
        let t = build_record(&pool, host()).await.unwrap().transcription;
        assert_eq!((t.engine.as_str(), t.on_device), ("Whisper", true));
    }

    #[tokio::test]
    async fn retention_destinations_and_regions_are_real() {
        use crate::database::repositories::webhook::WebhooksRepository;
        let pool = test_pool().await;
        crate::settings::kv::set_setting(&pool, "retention_audio", "30d").await.unwrap();
        crate::settings::kv::set_setting(&pool, "retention_text", "90d").await.unwrap();
        WebhooksRepository::create_destination(&pool, "Maskin", "https://hooks.maskin.ai/in", None, true, true).await.unwrap();
        let off = WebhooksRepository::create_destination(&pool, "Old CRM", "https://crm.example.com/h", None, false, true)
            .await
            .unwrap();
        sqlx::query("UPDATE webhooks SET enabled = 0 WHERE id = ?").bind(&off.id).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1','x',datetime('now'),datetime('now'))")
            .execute(&pool)
            .await
            .unwrap();
        RecordingExtrasRepository::save(
            &pool,
            "m1",
            &RecordingExtras {
                consent: Some(ConsentRecord { announced_at: "2026-09-30T10:00:00Z".into(), region: "DE".into(), language: "de".into(), wording: "w".into(), strict: true, participants: vec![] }),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let r = build_record(&pool, host()).await.unwrap();
        assert_eq!((r.retention.audio, r.retention.text), (Period::Days30, Period::Days90));
        assert_eq!(r.destinations.len(), 1);
        assert_eq!((r.destinations[0].name.as_str(), r.destinations[0].host.as_str()), ("Maskin", "hooks.maskin.ai"));
        assert!(r.destinations[0].sends_transcript);
        assert_eq!(r.consent_regions_used, vec!["DE".to_string()]);
    }

    #[test]
    fn serializes_in_the_shape_the_frontend_reads() {
        let r = ProcessingRecord {
            device: "iPad13,4".into(),
            device_kind: "iPad".into(),
            transcription: TranscriptionInfo { engine: "Parakeet".into(), provider: "parakeet".into(), model: "m".into(), on_device: true, engines: vec![], language: None },
            outcome: OutcomeInfo { provider: "builtin-ai".into(), model: "gemma".into(), on_device: true, sends_transcript_off_device: false },
            retention: RetentionInfo { audio: Period::Days30, text: Period::Keep, delete_audio_after_outcome: false },
            destinations: vec![],
            encrypted_at_rest: None,
            encrypted_at_rest_by: None,
            passcode_set: Some(false),
            app_level_encryption: false,
            consent_regions_used: vec![],
            process_on: "device".into(),
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["retention"]["audio"], "30d");
        assert_eq!(v["retention"]["text"], "keep");
        assert_eq!(v["outcome"]["onDevice"], true);
        assert_eq!(v["outcome"]["sendsTranscriptOffDevice"], false);
        assert!(v["encryptedAtRest"].is_null());
        assert_eq!(v["passcodeSet"], false);
        assert_eq!(v["consentRegionsUsed"], serde_json::json!([]));
        assert_eq!(v["processOn"], "device");
    }
}
