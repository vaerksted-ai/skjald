//! Settings › "Process on": Device or Cloud.
//!
//! Device is the default. Cloud is the paid plan's alternative: the audio is uploaded to Skjald
//! Cloud (`cloud/` in this repo, never the archived `backend/`), which sends back a transcript
//! and an outcome. This module holds the preference and the client contract; `cloud_client` is
//! the HTTP client and `cloud_run` stores what comes back. Cloud only takes effect when a
//! service URL and token are stored (`cloud_run::connection`), and until then:
//!
//! - Cloud cannot be saved (`api_set_process_on` refuses it), and
//! - a stored Cloud is treated as Device ([`effective`]), so the processing record and every
//!   privacy sentence built from it never claim Cloud when the audio in fact stays here.
//!
//! The contract, implemented by `cloud/` (documented in its README; change both together):
//!
//! ```text
//! POST   /v1/jobs               audio (resumable upload) + metadata  -> { jobId }
//! GET    /v1/jobs/{id}          -> { status, transcribedUntil }
//! GET    /v1/jobs/{id}/result   -> { transcript, outcome }
//! DELETE /v1/jobs/{id}          removes the uploaded audio
//! Authorization: Bearer <session token, or a static beta key>
//! X-Skjald-Client: ios/<version> | macos/<version>   (every request)
//! ```

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::State;

use crate::retention::{get_setting, set_setting};
use crate::state::AppState;

pub const PROCESS_ON_KEY: &str = "process_on";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProcessOn {
    Device,
    Cloud,
}

impl ProcessOn {
    pub fn as_str(self) -> &'static str {
        match self {
            ProcessOn::Device => "device",
            ProcessOn::Cloud => "cloud",
        }
    }

    /// Anything that is not exactly "cloud" is Device: a missing or damaged value must never
    /// send audio anywhere.
    pub fn parse(stored: Option<&str>) -> Self {
        match stored.map(str::trim) {
            Some("cloud") => ProcessOn::Cloud,
            _ => ProcessOn::Device,
        }
    }
}

/// What the person chose.
pub async fn load(pool: &SqlitePool) -> ProcessOn {
    ProcessOn::parse(get_setting(pool, PROCESS_ON_KEY).await.as_deref())
}

/// What actually happens to the audio: the choice, unless there is nothing to send it to
/// (no service URL and token stored, see `cloud_run`).
pub fn resolve(chosen: ProcessOn, backend_available: bool) -> ProcessOn {
    if backend_available { chosen } else { ProcessOn::Device }
}

pub async fn effective(pool: &SqlitePool) -> ProcessOn {
    resolve(load(pool).await, crate::cloud_run::is_configured(pool).await)
}

// --- The client contract -------------------------------------------------------------

/// What accompanies the audio. Nothing else about the person or the device is sent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JobRequest {
    /// Always "auto": transcription language is auto only.
    pub language: String,
    /// The person's vocabulary, so names come out spelled as they spell them.
    pub vocabulary: Vec<String>,
    /// Markers dropped while recording, in milliseconds from the start.
    pub markers_ms: Vec<u64>,
    /// "iphone", "ipad", "mac" or "watch".
    pub source: String,
    /// The meeting's summary language; absent lets the model follow the transcript.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobHandle {
    pub job_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Queued,
    Transcribing,
    Writing,
    Done,
    Failed,
    /// `DELETE /v1/jobs/{id}` stopped it (contract v3).
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStatus {
    pub status: JobState,
    /// Seconds of audio transcribed so far: what "The write-up stopped 31 minutes in" reads.
    pub transcribed_until: f64,
}

/// One spoken line, in the shape the local pipeline produces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultLine {
    pub start: f64,
    pub end: f64,
    pub speaker: Option<String>,
    pub text: String,
}

/// One voice the service found (contract v3, Diarization): an averaged, L2-normalised embedding
/// made with the same model as the voice prints on the device, so the device can match it. It is
/// matched against the prints stored here and never leaves the device again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSpeaker {
    /// `S1`, `S2`...: what `transcript[].speaker` says.
    pub id: String,
    #[serde(default)]
    pub seconds: f64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub embedding: Vec<f32>,
    #[serde(default)]
    pub embedding_model: String,
}

/// `null` reads as the empty value (a job whose diarization failed may say `speakers: null`).
fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobResult {
    pub transcript: Vec<ResultLine>,
    /// Who spoke (contract v3). Empty when the service did not diarize.
    #[serde(default, deserialize_with = "null_as_default")]
    pub speakers: Vec<CloudSpeaker>,
    /// The outcome, as the JSON the local writer produces.
    pub outcome: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CloudError {
    #[error("Cloud processing is not available yet.")]
    NotAvailable,
    /// No session token is stored at all.
    #[error("Skjald Cloud is not signed in.")]
    NotSignedIn,
    /// The service refused the session token (401): the person is signed out and must sign in again.
    #[error("Sign in to use Skjald Cloud")]
    SignInRequired,
    /// 426 `upgrade_required`: this build is older than the service accepts.
    #[error("Update Skjald to keep using Cloud")]
    UpgradeRequired { min_version: Option<String> },
    /// The job was cancelled here or on another device, or the service no longer has it.
    #[error("Cancelled")]
    Cancelled,
    #[error("The cloud service answered with an error: {0}")]
    Service(String),
    /// 402 `no_plan`: the free trial's words are used and there is no subscription.
    /// (The frontend classifier, `cloudState.ts`, matches "needs a plan".)
    #[error("Skjald Cloud needs a plan. Your free words are used up.")]
    NoPlan,
    /// 402 `quota_exceeded`: the plan's words for this period are gone. (The classifier matches
    /// "words for this month are used up".)
    #[error("Your plan's words for this month are used up. The recording stays on this device.")]
    QuotaExceeded,
    /// 503 `capacity`: the service has stopped taking work for today.
    #[error("Skjald Cloud is full for today. Try again tomorrow, or process this one on the device.")]
    Capacity,
    /// 429: too many requests; `Retry-After` in seconds (0 when the service gave none).
    #[error("Skjald Cloud asked us to wait. Try again in {} seconds.", retry_after_secs)]
    RateLimited { retry_after_secs: u64 },
}

/// A client for Skjald Cloud. The audio is read from `audio_path` and uploaded by the
/// implementation; nothing is sent by [`UnavailableProcessor`].
#[async_trait]
pub trait CloudProcessor: Send + Sync {
    async fn submit(&self, audio_path: &std::path::Path, request: &JobRequest) -> Result<JobHandle, CloudError>;
    async fn status(&self, job: &JobHandle) -> Result<JobStatus, CloudError>;
    async fn result(&self, job: &JobHandle) -> Result<JobResult, CloudError>;
    /// Removes the uploaded audio. Called as soon as the result is stored.
    async fn delete(&self, job: &JobHandle) -> Result<(), CloudError>;
}

/// A processor that refuses everything and sends nothing.
pub struct UnavailableProcessor;

#[async_trait]
impl CloudProcessor for UnavailableProcessor {
    async fn submit(&self, _: &std::path::Path, _: &JobRequest) -> Result<JobHandle, CloudError> {
        Err(CloudError::NotAvailable)
    }
    async fn status(&self, _: &JobHandle) -> Result<JobStatus, CloudError> {
        Err(CloudError::NotAvailable)
    }
    async fn result(&self, _: &JobHandle) -> Result<JobResult, CloudError> {
        Err(CloudError::NotAvailable)
    }
    async fn delete(&self, _: &JobHandle) -> Result<(), CloudError> {
        Err(CloudError::NotAvailable)
    }
}

// --- Commands ------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessOnSetting {
    /// What the person chose.
    pub chosen: ProcessOn,
    /// What happens to the audio: Device whenever `available` is false.
    pub effective: ProcessOn,
    /// Whether Cloud can be chosen at all.
    pub available: bool,
}

async fn current(pool: &SqlitePool) -> ProcessOnSetting {
    let chosen = load(pool).await;
    let available = crate::cloud_run::is_configured(pool).await;
    ProcessOnSetting { chosen, effective: resolve(chosen, available), available }
}

#[tauri::command]
pub async fn api_get_process_on(state: State<'_, AppState>) -> Result<ProcessOnSetting, String> {
    Ok(current(state.db_manager.pool()).await)
}

#[tauri::command]
pub async fn api_set_process_on(state: State<'_, AppState>, mode: ProcessOn) -> Result<ProcessOnSetting, String> {
    let pool = state.db_manager.pool();
    if mode == ProcessOn::Cloud && !crate::cloud_run::is_configured(pool).await {
        return Err(CloudError::NotAvailable.to_string());
    }
    set_setting(pool, PROCESS_ON_KEY, mode.as_str())
        .await
        .map_err(|e| format!("Failed to save where processing happens: {e}"))?;
    Ok(current(pool).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[test]
    fn only_the_exact_word_cloud_means_cloud() {
        assert_eq!(ProcessOn::parse(None), ProcessOn::Device);
        assert_eq!(ProcessOn::parse(Some("device")), ProcessOn::Device);
        assert_eq!(ProcessOn::parse(Some("Cloud")), ProcessOn::Device);
        assert_eq!(ProcessOn::parse(Some("garbage")), ProcessOn::Device);
        assert_eq!(ProcessOn::parse(Some(" cloud ")), ProcessOn::Cloud);
    }

    #[test]
    fn cloud_is_device_while_there_is_no_backend() {
        assert_eq!(resolve(ProcessOn::Cloud, false), ProcessOn::Device);
        assert_eq!(resolve(ProcessOn::Cloud, true), ProcessOn::Cloud);
        assert_eq!(resolve(ProcessOn::Device, true), ProcessOn::Device);
    }

    #[test]
    fn serializes_in_the_shape_the_frontend_reads() {
        let v = serde_json::to_value(ProcessOnSetting {
            chosen: ProcessOn::Cloud,
            effective: ProcessOn::Device,
            available: false,
        })
        .unwrap();
        assert_eq!(v["chosen"], "cloud");
        assert_eq!(v["effective"], "device");
        assert_eq!(v["available"], false);
        let s = serde_json::to_value(JobStatus { status: JobState::Writing, transcribed_until: 1.5 }).unwrap();
        assert_eq!(s["status"], "writing");
        assert_eq!(s["transcribedUntil"], 1.5);
    }

    #[tokio::test]
    async fn the_choice_is_stored_and_a_stored_cloud_does_not_take_effect() {
        let pool = test_pool().await;
        assert_eq!(load(&pool).await, ProcessOn::Device);
        set_setting(&pool, PROCESS_ON_KEY, "cloud").await.unwrap();
        assert_eq!(load(&pool).await, ProcessOn::Cloud);
        assert_eq!(effective(&pool).await, ProcessOn::Device);
    }

    #[tokio::test]
    async fn the_unavailable_processor_sends_nothing() {
        let p = UnavailableProcessor;
        let req = JobRequest { language: "auto".into(), vocabulary: vec![], markers_ms: vec![], source: "mac".into(), summary_language: None };
        assert_eq!(p.submit(std::path::Path::new("x.m4a"), &req).await, Err(CloudError::NotAvailable));
    }
}
