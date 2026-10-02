//! iPhone upload to Skjald Cloud that survives a locked phone, a suspended app and a killed
//! process: the [`UploadTransport`] that `cloud_client` uses on iOS.
//!
//! A `reqwest` upload dies when iOS suspends the app. Here the work is done by a *background*
//! `URLSession` (`CloudUploader.swift` in `tauri-plugin-recording-session`): the system keeps
//! sending with the phone locked, and relaunches the app when the answer arrives. This module
//! starts it, shows its progress, and turns the service's answer into a [`JobHandle`].
//!
//! Persistence: the native side keeps one record per *key* in
//! `Application Support/cloud-uploads/state.json` (the audio path, the body file, and after the
//! task ends the HTTP status and body; never the token). It is the source of truth, there is no
//! second copy in the settings table. **The key is the caller's id for the upload: use the meeting
//! id** ([`transport_for`]). [`transport`] keys by the audio file path.
//!
//! ## For the record path (what to call)
//! - Normal run, app in the foreground: `HttpCloudProcessor::with_transport(url, token,
//!   cloud_upload_ios::transport_for(meeting_id))`; `submit` returns when the answer is in.
//! - **After a relaunch** (the app was killed or the upload finished while it was away): the
//!   `submit` future is gone. At launch/foreground call [`pending`] to see which keys exist, and
//!   [`take_finished`]`(key)` for a finished one: `Some(Ok(JobHandle))` means the audio is on the
//!   service and polling can start with that job id; `Some(Err(f))` is a failure (`f.retryable`:
//!   iOS cancelled the transfer, e.g. a force quit; start `submit` again). `None` means "still
//!   uploading" (or no record): call `transport_for(key).upload(..)` with the same audio path to
//!   re-attach (it does not restart a live upload) and wait.
//! - [`cancel`]`(key)` stops the transfer and deletes the body file. Dropping the `upload` future
//!   does NOT cancel it, on purpose: the transfer is meant to outlive the app.
//!
//! Limits: a swipe-up force quit makes iOS cancel background transfers (record `failed`,
//! `retryable`). A crash, jetsam or a suspended app does not.

use serde::Deserialize;

use crate::cloud_processing::{CloudError, JobHandle};

/// How the service's answer to `POST /v1/jobs` reads. 2xx carries `{jobId}`; 401 is "not signed
/// in"; anything else is the service's `{error}`, or the status when there is none (a proxy's HTML
/// page never ends up in a sentence the person reads).
#[allow(dead_code)]
pub(crate) fn interpret_answer(status: u16, body: Option<&str>) -> Result<JobHandle, CloudError> {
    if (200..300).contains(&status) {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Accepted {
            job_id: String,
        }
        return match body.and_then(|b| serde_json::from_str::<Accepted>(b).ok()) {
            Some(a) if !a.job_id.is_empty() => Ok(JobHandle { job_id: a.job_id }),
            _ => Err(CloudError::Service("Unexpected answer from Skjald Cloud".into())),
        };
    }
    let value = body.and_then(|b| serde_json::from_str::<serde_json::Value>(b).ok());
    let code = value.as_ref().and_then(|v| v.get("code")).and_then(|c| c.as_str());
    // The same answers `cloud_client::fail` maps for a request this process makes itself.
    match (status, code) {
        (401, _) => return Err(CloudError::SignInRequired),
        (402, Some("no_plan")) => return Err(CloudError::NoPlan),
        (402, Some("quota_exceeded")) => return Err(CloudError::QuotaExceeded),
        (426, _) => {
            let min_version = value.as_ref().and_then(|v| v.get("minVersion")).and_then(|m| m.as_str()).map(str::to_string);
            return Err(CloudError::UpgradeRequired { min_version });
        }
        (503, Some("capacity")) => return Err(CloudError::Capacity),
        _ => {}
    }
    let message = value
        .and_then(|v| v.get("error").and_then(|e| e.as_str().map(str::to_string)))
        .unwrap_or_else(|| format!("HTTP {status}"));
    Err(CloudError::Service(message))
}

/// A failed upload. `retryable`: iOS cancelled the transfer (a force quit); the audio is intact
/// and starting again is safe.
#[derive(Debug)]
pub struct UploadFailure {
    pub error: CloudError,
    pub retryable: bool,
}

/// One upload the native side still holds.
#[derive(Debug, Clone)]
pub struct PendingUpload {
    pub key: String,
    pub audio_path: String,
    /// `uploading`, `finished` or `failed`.
    pub state: String,
    pub sent: u64,
    pub total: u64,
}

#[cfg(target_os = "ios")]
mod native {
    use std::path::Path;
    use std::sync::{Arc, OnceLock};

    use async_trait::async_trait;
    use tauri::{AppHandle, Wry};
    use tauri_plugin_recording_session::{CloudUploadState, RecordingSessionExt};

    use super::{interpret_answer, PendingUpload, UploadFailure};
    use crate::cloud_client::UploadTransport;
    use crate::cloud_processing::{CloudError, JobHandle, JobRequest};

    static APP: OnceLock<AppHandle<Wry>> = OnceLock::new();

    /// Gives this module the app handle. Call once from `setup`, before any upload is started.
    pub fn init(app: AppHandle<Wry>) {
        let _ = APP.set(app);
    }

    /// The handle `init` stored; `cloud_apple_ios` and `cloud_push_ios` share it.
    pub(crate) fn app_handle() -> Option<AppHandle<Wry>> {
        APP.get().cloned()
    }

    fn native<T: Send + 'static>(
        f: impl FnOnce(&AppHandle<Wry>) -> Result<T, tauri::plugin::mobile::PluginInvokeError> + Send + 'static,
    ) -> impl std::future::Future<Output = Result<T, CloudError>> {
        let handle = APP.get().cloned();
        async move {
            let handle = handle.ok_or_else(|| CloudError::Service("The uploader is not ready".into()))?;
            tokio::task::spawn_blocking(move || f(&handle))
                .await
                .map_err(|e| CloudError::Service(format!("Upload task failed: {e}")))?
                .map_err(|e| CloudError::Service(format!("Could not use the background uploader: {e}")))
        }
    }

    pub struct BackgroundUploadTransport {
        /// `None`: key by the audio path.
        key: Option<String>,
    }

    /// Keys uploads by the audio file path.
    pub fn transport() -> Arc<dyn UploadTransport> {
        Arc::new(BackgroundUploadTransport { key: None })
    }

    /// Keys uploads by `key` (the meeting id), so the record path can find it after a relaunch.
    pub fn transport_for(key: impl Into<String>) -> Arc<dyn UploadTransport> {
        Arc::new(BackgroundUploadTransport { key: Some(key.into()) })
    }

    fn failure_of(state: &CloudUploadState) -> UploadFailure {
        UploadFailure {
            error: CloudError::Service(state.error.clone().unwrap_or_else(|| "The upload failed.".into())),
            retryable: state.retryable,
        }
    }

    #[async_trait]
    impl UploadTransport for BackgroundUploadTransport {
        async fn upload(
            &self,
            base_url: &str,
            token: &str,
            audio_path: &Path,
            request: &JobRequest,
            on_progress: &(dyn Fn(u64, u64) + Send + Sync),
        ) -> Result<JobHandle, CloudError> {
            let audio = audio_path.to_string_lossy().to_string();
            let key = self.key.clone().unwrap_or_else(|| audio.clone());
            let metadata = serde_json::to_string(request).map_err(|e| CloudError::Service(e.to_string()))?;
            let (base, token) = (base_url.to_string(), token.to_string());

            // iOS cancelling a transfer (a force quit, delivered at the next launch) leaves an
            // interrupted record; one automatic restart per call.
            let mut restarts = 0;
            'start: loop {
                let (k, a, m, b, t) = (key.clone(), audio.clone(), metadata.clone(), base.clone(), token.clone());
                let c = crate::cloud_client::client_header();
                let mut state = native(move |h| h.recording_session().cloud_upload_start(k, b, t, a, m, c)).await?;
                let mut seq = -1i64;
                loop {
                    match state.kind.as_str() {
                        "finished" => {
                            let k = key.clone();
                            let _ = native(move |h| h.recording_session().cloud_upload_take(k)).await;
                            on_progress(state.total, state.total);
                            return interpret_answer(state.http_status.unwrap_or(0), state.response_body.as_deref());
                        }
                        "failed" => {
                            let k = key.clone();
                            let _ = native(move |h| h.recording_session().cloud_upload_take(k)).await;
                            if state.retryable && restarts < 1 {
                                restarts += 1;
                                continue 'start;
                            }
                            return Err(failure_of(&state).error);
                        }
                        "gone" | "cancelled" => return Err(CloudError::Service("Cancelled".into())),
                        _ => {}
                    }
                    if state.total > 0 {
                        on_progress(state.sent, state.total);
                    }
                    seq = seq.max(state.seq);
                    let k = key.clone();
                    state = native(move |h| h.recording_session().cloud_upload_wait(k, seq, 25_000)).await?;
                }
            }
        }
    }

    /// Uploads the native side still holds (none removed). Call at launch / foreground.
    pub async fn pending() -> Vec<PendingUpload> {
        match native(|h| h.recording_session().cloud_upload_list()).await {
            Ok(list) => list
                .into_iter()
                .map(|s| PendingUpload { key: s.key, audio_path: s.audio_path, state: s.kind, sent: s.sent, total: s.total })
                .collect(),
            Err(e) => {
                log::warn!("cloud upload: could not list pending uploads: {e}");
                Vec::new()
            }
        }
    }

    /// The outcome of a finished upload for `key`, once (the record is forgotten). `None`: nothing
    /// held for this key, or it is still uploading.
    pub async fn take_finished(key: &str) -> Option<Result<JobHandle, UploadFailure>> {
        let k = key.to_string();
        let state = native(move |h| h.recording_session().cloud_upload_take(k)).await.ok()?;
        if state.found == Some(false) {
            return None;
        }
        match state.kind.as_str() {
            "finished" => Some(
                interpret_answer(state.http_status.unwrap_or(0), state.response_body.as_deref())
                    .map_err(|error| UploadFailure { error, retryable: false }),
            ),
            "failed" => Some(Err(failure_of(&state))),
            _ => None,
        }
    }

    /// Stops the transfer for `key` and deletes its body file and record.
    pub async fn cancel(key: &str) {
        let k = key.to_string();
        if let Err(e) = native(move |h| h.recording_session().cloud_upload_cancel(k)).await {
            log::warn!("cloud upload: cancel failed: {e}");
        }
    }
}

#[cfg(target_os = "ios")]
pub use native::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_answer_gives_the_job_id() {
        let h = interpret_answer(202, Some(r#"{"jobId":"abc"}"#)).unwrap();
        assert_eq!(h.job_id, "abc");
    }

    #[test]
    fn accepted_without_a_job_id_is_an_error() {
        assert!(matches!(interpret_answer(202, Some("{}")), Err(CloudError::Service(_))));
        assert!(matches!(interpret_answer(200, None), Err(CloudError::Service(_))));
    }

    #[test]
    fn unauthorized_means_sign_in_again() {
        assert!(matches!(interpret_answer(401, Some(r#"{"error":"x"}"#)), Err(CloudError::SignInRequired)));
    }

    #[test]
    fn plan_quota_capacity_and_upgrade_answers_keep_their_meaning() {
        assert!(matches!(interpret_answer(402, Some(r#"{"error":"x","code":"no_plan"}"#)), Err(CloudError::NoPlan)));
        assert!(matches!(interpret_answer(402, Some(r#"{"error":"x","code":"quota_exceeded"}"#)), Err(CloudError::QuotaExceeded)));
        assert!(matches!(interpret_answer(503, Some(r#"{"error":"x","code":"capacity"}"#)), Err(CloudError::Capacity)));
        match interpret_answer(426, Some(r#"{"error":"x","code":"upgrade_required","minVersion":"0.5.0"}"#)) {
            Err(CloudError::UpgradeRequired { min_version }) => assert_eq!(min_version.as_deref(), Some("0.5.0")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn service_error_text_is_used_and_html_is_not() {
        match interpret_answer(400, Some(r#"{"error":"Send the audio as multipart field 'audio'"}"#)) {
            Err(CloudError::Service(m)) => assert_eq!(m, "Send the audio as multipart field 'audio'"),
            other => panic!("{other:?}"),
        }
        match interpret_answer(502, Some("<html>Bad gateway</html>")) {
            Err(CloudError::Service(m)) => assert_eq!(m, "HTTP 502"),
            other => panic!("{other:?}"),
        }
    }
}
