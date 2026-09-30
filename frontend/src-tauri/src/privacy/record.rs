//! The processing record: the facts a record of processing asks for, read from
//! what this device is actually configured to do, not written by hand.

use crate::database::repositories::setting::SettingsRepository;
use crate::database::repositories::webhook::WebhooksRepository;
use crate::retention::{self, Period};
use serde::Serialize;
use sqlx::SqlitePool;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionInfo {
    /// "Whisper", "Parakeet", or the provider's own name for a cloud one.
    pub engine: String,
    /// The provider key as stored ("localWhisper", "parakeet", "deepgram", …).
    pub provider: String,
    pub model: String,
    /// False when audio is sent to a cloud transcription service.
    pub on_device: bool,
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
    /// What `encrypted_at_rest` rests on: "fileVault", or null when unknown.
    pub encrypted_at_rest_by: Option<String>,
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
}

pub async fn build_record(pool: &SqlitePool, host: HostFacts) -> Result<ProcessingRecord, String> {
    let db = |what: &'static str| move |e: sqlx::Error| format!("Failed to load {what}: {e}");

    let transcript = SettingsRepository::get_transcript_config(pool).await.map_err(db("the transcription setting"))?;
    let (t_provider, t_model) = match transcript {
        Some(t) if !t.provider.trim().is_empty() => (t.provider, t.model),
        _ => ("parakeet".to_string(), crate::config::DEFAULT_PARAKEET_MODEL.to_string()),
    };
    let transcription = TranscriptionInfo {
        engine: engine_label(&t_provider),
        on_device: matches!(t_provider.as_str(), "localWhisper" | "parakeet"),
        provider: t_provider,
        model: t_model,
    };

    let setting = SettingsRepository::get_model_config(pool).await.map_err(db("the outcome model setting"))?;
    let outcome = match setting {
        None => OutcomeInfo { provider: String::new(), model: String::new(), on_device: true, sends_transcript_off_device: false },
        Some(s) => {
            let provider = s.provider.trim().to_string();
            let (model, on_device) = match provider.to_lowercase().as_str() {
                "builtin-ai" | "local-llama" | "localllama" => (s.model.clone(), true),
                "ollama" => (s.model.clone(), is_local_endpoint(s.ollama_endpoint.as_deref(), true)),
                "custom-openai" => {
                    let custom = SettingsRepository::get_custom_openai_config(pool)
                        .await
                        .map_err(db("the custom endpoint"))?;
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
        encrypted_at_rest: host.disk_encrypted,
        encrypted_at_rest_by: host.disk_encrypted_by,
        app_level_encryption: false,
        consent_regions_used: regions.into_iter().map(|(r,)| r).collect(),
        process_on: crate::cloud_processing::effective(pool).await.as_str().to_string(),
    })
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

/// iPhone and iPad encrypt app storage, but whether a passcode protects the
/// key is not something an app can read here; other platforms are not probed.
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

#[tauri::command]
pub async fn api_get_processing_record(state: tauri::State<'_, crate::state::AppState>) -> Result<ProcessingRecord, String> {
    let device = crate::webhooks::outcome::device_model();
    let (disk_encrypted, disk_encrypted_by) =
        tokio::task::spawn_blocking(probe_disk_encryption).await.unwrap_or((None, None));
    build_record(
        state.db_manager.pool(),
        HostFacts { device_kind: device_kind(&device), device, disk_encrypted, disk_encrypted_by },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::recording_extras::{ConsentRecord, RecordingExtras, RecordingExtrasRepository};
    use crate::test_support::test_pool;

    fn host() -> HostFacts {
        HostFacts { device: "Mac14,2".into(), device_kind: "Mac".into(), disk_encrypted: Some(true), disk_encrypted_by: Some("fileVault".into()) }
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

    async fn set_model(pool: &SqlitePool, provider: &str, model: &str, endpoint: Option<&str>) {
        SettingsRepository::save_model_config(pool, provider, model, "large-v3", endpoint).await.unwrap();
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
        SettingsRepository::save_transcript_config(&pool, "deepgram", "nova-2").await.unwrap();
        let t = build_record(&pool, host()).await.unwrap().transcription;
        assert_eq!((t.engine.as_str(), t.model.as_str(), t.on_device), ("Deepgram", "nova-2", false));
        SettingsRepository::save_transcript_config(&pool, "localWhisper", "large-v3").await.unwrap();
        let t = build_record(&pool, host()).await.unwrap().transcription;
        assert_eq!((t.engine.as_str(), t.on_device), ("Whisper", true));
    }

    #[tokio::test]
    async fn retention_destinations_and_regions_are_real() {
        use crate::database::repositories::webhook::WebhooksRepository;
        let pool = test_pool().await;
        retention::set_setting(&pool, "retention_audio", "30d").await.unwrap();
        retention::set_setting(&pool, "retention_text", "90d").await.unwrap();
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
            transcription: TranscriptionInfo { engine: "Parakeet".into(), provider: "parakeet".into(), model: "m".into(), on_device: true },
            outcome: OutcomeInfo { provider: "builtin-ai".into(), model: "gemma".into(), on_device: true, sends_transcript_off_device: false },
            retention: RetentionInfo { audio: Period::Days30, text: Period::Keep, delete_audio_after_outcome: false },
            destinations: vec![],
            encrypted_at_rest: None,
            encrypted_at_rest_by: None,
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
        assert_eq!(v["consentRegionsUsed"], serde_json::json!([]));
        assert_eq!(v["processOn"], "device");
    }
}
