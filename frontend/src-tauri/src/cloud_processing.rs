//! Settings › "Process on": Device or Cloud.
//!
//! Device is the only mode that runs today. Cloud is the paid plan's alternative: the audio
//! is uploaded to the Maskin infrastructure (a service outside this repo, never the archived
//! `backend/`), which sends back a transcript and an outcome. This module holds the
//! preference and the client contract; [`BACKEND_AVAILABLE`] stays false until a client for
//! that service is written, and while it is false:
//!
//! - Cloud cannot be saved (`api_set_process_on` refuses it), and
//! - a stored Cloud is treated as Device ([`effective`]), so the processing record and every
//!   privacy sentence built from it never claim Cloud when the audio in fact stays here.
//!
//! The contract, as proposed to the Maskin team (not agreed yet; paths are versioned so it can
//! change without breaking a shipped client):
//!
//! ```text
//! POST   /v1/jobs               audio (resumable upload) + metadata  -> { jobId }
//! GET    /v1/jobs/{id}          -> { status, transcribedUntil }
//! GET    /v1/jobs/{id}/result   -> { transcript, outcome }
//! DELETE /v1/jobs/{id}          removes the uploaded audio
//! Authorization: Bearer <Skjald Cloud account token>
//! ```

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::State;

use crate::retention::{get_setting, set_setting};
use crate::state::AppState;

/// True once a [`CloudProcessor`] that talks to the Maskin service exists.
pub const BACKEND_AVAILABLE: bool = false;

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

/// What actually happens to the audio: the choice, unless the backend it needs is missing.
pub fn resolve(chosen: ProcessOn, backend_available: bool) -> ProcessOn {
    if backend_available { chosen } else { ProcessOn::Device }
}

pub async fn effective(pool: &SqlitePool) -> ProcessOn {
    resolve(load(pool).await, BACKEND_AVAILABLE)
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobResult {
    pub transcript: Vec<ResultLine>,
    /// The outcome, as the JSON the local writer produces.
    pub outcome: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CloudError {
    #[error("Cloud processing is not available yet.")]
    NotAvailable,
    #[error("Skjald Cloud is not signed in.")]
    NotSignedIn,
    #[error("The cloud service answered with an error: {0}")]
    Service(String),
}

/// A client for the Maskin service. The audio is read from `audio_path` and uploaded by the
/// implementation; nothing is sent by [`UnavailableProcessor`].
#[async_trait]
pub trait CloudProcessor: Send + Sync {
    async fn submit(&self, audio_path: &std::path::Path, request: &JobRequest) -> Result<JobHandle, CloudError>;
    async fn status(&self, job: &JobHandle) -> Result<JobStatus, CloudError>;
    async fn result(&self, job: &JobHandle) -> Result<JobResult, CloudError>;
    /// Removes the uploaded audio. Called as soon as the result is stored.
    async fn delete(&self, job: &JobHandle) -> Result<(), CloudError>;
}

/// The processor while [`BACKEND_AVAILABLE`] is false: refuses everything, sends nothing.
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
    ProcessOnSetting { chosen, effective: resolve(chosen, BACKEND_AVAILABLE), available: BACKEND_AVAILABLE }
}

#[tauri::command]
pub async fn api_get_process_on(state: State<'_, AppState>) -> Result<ProcessOnSetting, String> {
    Ok(current(state.db_manager.pool()).await)
}

#[tauri::command]
pub async fn api_set_process_on(state: State<'_, AppState>, mode: ProcessOn) -> Result<ProcessOnSetting, String> {
    let pool = state.db_manager.pool();
    if mode == ProcessOn::Cloud && !BACKEND_AVAILABLE {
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
        let req = JobRequest { language: "auto".into(), vocabulary: vec![], markers_ms: vec![], source: "mac".into() };
        assert_eq!(p.submit(std::path::Path::new("x.m4a"), &req).await, Err(CloudError::NotAvailable));
    }
}
