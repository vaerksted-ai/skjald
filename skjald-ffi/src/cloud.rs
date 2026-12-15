//! Skjald Cloud: the account, "Process on", and the cloud job for a recording.
//!
//! Everything here is `skjald_core::cloud`; no behaviour lives in this file. What only the iPhone
//! can do is Swift's, through two foreign traits registered once at launch:
//!
//! - [`CloudUploader`]: the background `URLSession` upload (it survives a locked phone and a
//!   suspended app) and what became of an upload after a relaunch. Without one the core uploads
//!   in-process with reqwest, which dies when iOS suspends the app.
//! - [`CloudPushTokenProvider`]: the APNs token handed to the service after sign-in.
//!
//! The Apple sign-in credential and the StoreKit signed transaction go the other way, as plain
//! arguments: `cloud_sign_in_apple` and `cloud_register_entitlement`.
//!
//! Events (through the event listener, same names and payloads as the Tauri app): `outcome-written`
//! and `outcome-failed` (`{"meetingId"}`, plus `"error"`), `retranscription-progress`,
//! `retranscription-complete` and `retranscription-error` (each with `meetingId`).

use crate::{SkjaldCore, SkjaldError};
use skjald_core::cloud::account::{self, CloudStatus};
use skjald_core::cloud::client::UploadTransport;
use skjald_core::cloud::jobs::{self, JobEnv};
use skjald_core::cloud::processing::{self, CloudError, JobHandle, JobRequest, ProcessOn};
use skjald_core::cloud::{run, seams, waiting};
use std::path::Path;
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------------------------

/// Who is signed in and what the plan allows. Words are the plan's unit (a transcript's words).
#[derive(Debug, Clone, uniffi::Record)]
pub struct CloudAccountStatus {
    pub signed_in: bool,
    pub email: Option<String>,
    pub tier_id: Option<String>,
    pub tier_name: Option<String>,
    /// Words the plan allows per period; 0 for a beta key.
    pub tier_words_per_period: f64,
    /// "active", "expired", ...: the service's word.
    pub subscription_status: Option<String>,
    /// RFC3339.
    pub subscription_expires_at: Option<String>,
    pub will_renew: bool,
    /// Words used this period, and the limit; both 0 without a plan.
    pub usage_words: f64,
    pub usage_limit_words: f64,
    pub period_start: Option<String>,
    pub period_end: Option<String>,
    /// Free words left on the trial, when there is one.
    pub trial_words_left: Option<f64>,
    /// The UUID to hand StoreKit as the app account token.
    pub app_account_token: Option<String>,
    /// The numbers are the last ones the service gave; it could not be reached now.
    pub stale: bool,
    /// A plain sentence for the row when something is wrong.
    pub error: Option<String>,
    /// Where this install talks to.
    pub service_url: Option<String>,
    /// "session", or "static" for a pasted beta key.
    pub token_kind: Option<String>,
}

impl From<CloudStatus> for CloudAccountStatus {
    fn from(s: CloudStatus) -> Self {
        let tier = s.tier.as_ref();
        let usage = s.usage.as_ref();
        CloudAccountStatus {
            signed_in: s.signed_in,
            email: s.account.and_then(|a| a.email),
            tier_id: tier.map(|t| t.id.clone()),
            tier_name: tier.map(|t| t.name.clone()),
            tier_words_per_period: tier.map_or(0.0, |t| t.words_per_period),
            subscription_status: s.subscription.as_ref().map(|x| x.status.clone()),
            subscription_expires_at: s.subscription.as_ref().and_then(|x| x.expires_at.clone()),
            will_renew: s.subscription.as_ref().map_or(false, |x| x.will_renew),
            usage_words: usage.map_or(0.0, |u| u.words),
            usage_limit_words: usage.map_or(0.0, |u| u.limit_words),
            period_start: usage.and_then(|u| u.period_start.clone()),
            period_end: usage.and_then(|u| u.period_end.clone()),
            trial_words_left: s.trial_words_left,
            app_account_token: s.app_account_token,
            stale: s.stale,
            error: s.error,
            service_url: s.service_url,
            token_kind: s.token_kind,
        }
    }
}

/// Settings > Process on.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CloudProcessOn {
    /// "device" | "ask" | "cloud" | "cloud_only": what the person chose (or, with nothing chosen, the
    /// default for them). "cloud_only" is reported faithfully even while `available` is false: the
    /// person wants Cloud, and their takes wait on the device until they sign in and subscribe.
    pub chosen: String,
    /// What happens to a meeting nobody answered for: "device" whenever `available` is false and
    /// with "ask"; "cloud" for "cloud" and "cloud_only" once connected.
    pub effective: String,
    /// Whether Cloud can happen at all (a service address and a token are stored).
    pub available: bool,
}

impl From<processing::ProcessOnSetting> for CloudProcessOn {
    fn from(p: processing::ProcessOnSetting) -> Self {
        CloudProcessOn { chosen: p.chosen.as_str().into(), effective: p.effective.as_str().into(), available: p.available }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CloudEntitlement {
    pub tier: Option<String>,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CloudTopup {
    /// Hours the purchase added (a pack).
    pub hours: u32,
    /// False when the service already had this purchase: nothing more was added.
    pub credited: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CloudDeleteResult {
    /// The service confirmed it erased the account.
    pub service_deleted: bool,
    /// Set when `service_deleted` is false: why, in a sentence.
    pub message: Option<String>,
}

/// Where a recording's cloud job stands.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CloudJobProgress {
    /// A job runs in this process (upload, wait or store).
    pub running: bool,
    /// The service holds a job for this meeting that is not settled yet.
    pub sent: bool,
    pub transcribed_until: Option<f64>,
    /// "queued" | "transcribing" | "writing" | "done" | "failed" | "cancelled".
    pub status: Option<String>,
    pub failure_reason: Option<String>,
}

impl From<jobs::JobProgress> for CloudJobProgress {
    fn from(p: jobs::JobProgress) -> Self {
        CloudJobProgress {
            running: p.running,
            sent: p.sent,
            transcribed_until: p.transcribed_until,
            status: p.status,
            failure_reason: p.failure_reason,
        }
    }
}

/// A take waiting for Skjald Cloud.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CloudWaitingMeeting {
    pub meeting_id: String,
    /// "offline" | "no_plan" | "quota" | "server" | "sign_in" | "unknown".
    pub reason: String,
    /// Retried by itself (offline, server, unknown); the others wait for the person or the month.
    pub transient: bool,
    /// RFC3339.
    pub since: String,
    pub attempts: u32,
    pub next_attempt_at: Option<String>,
}

impl From<waiting::WaitingMeeting> for CloudWaitingMeeting {
    fn from(w: waiting::WaitingMeeting) -> Self {
        CloudWaitingMeeting {
            meeting_id: w.meeting_id,
            reason: w.reason.as_str().to_string(),
            transient: w.transient,
            since: w.since,
            attempts: w.attempts.max(0) as u32,
            next_attempt_at: w.next_attempt_at,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CloudRetryReport {
    pub waiting: u64,
    pub started: u64,
    pub not_due: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CloudResumeReport {
    pub pending: u64,
    pub finished: u64,
    pub failed: u64,
    pub still_running: u64,
}

// ---------------------------------------------------------------------------------------------
// The iPhone seams (Swift implements these)
// ---------------------------------------------------------------------------------------------

/// What the service answered to `POST /v1/jobs` when Swift's URLSession sent the audio.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CloudUploadAnswer {
    pub status: u16,
    pub body: Option<String>,
}

/// What became of an upload after a relaunch.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum CloudAdoption {
    /// The upload finished while the app was away: this is the job.
    Finished { answer: CloudUploadAnswer },
    /// The transfer failed (`message` is a sentence; iOS cancelled it, for instance).
    Failed { message: String },
    StillUploading,
    /// Nothing says it reached the service.
    Lost,
}

/// Implemented in Swift: the background `URLSession` upload of a recording to Skjald Cloud.
#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait CloudUploader: Send + Sync {
    /// Sends `audio_path` as `POST {base_url}/v1/jobs` (multipart: `metadata` first, then `audio`,
    /// with a Content-Length) with `Authorization: Bearer {token}` and `X-Skjald-Client:
    /// {client_header}`, and returns the service's answer. `request_json` is the metadata part.
    /// `key` identifies the upload for `cancel` and `adopt` (the audio path). Dropping the Rust
    /// future does not stop the transfer: it is meant to outlive the app.
    async fn upload(
        &self,
        key: String,
        base_url: String,
        token: String,
        client_header: String,
        audio_path: String,
        request_json: String,
    ) -> Result<CloudUploadAnswer, SkjaldError>;
    /// Stops the transfer for this key and deletes its body file.
    fn cancel(&self, key: String);
    /// What happened to the upload with this key while the app was away.
    async fn adopt(&self, key: String) -> CloudAdoption;
    /// The job ids the service holds for this device, so a push or a background task can look at
    /// them while the app is away (the native layer keeps them with the connection).
    fn configure_poll(&self, base_url: String, session_token: String, job_ids: Vec<String>);
}

/// Implemented in Swift: the APNs token, when the system has given one.
#[uniffi::export(with_foreign)]
pub trait CloudPushTokenProvider: Send + Sync {
    /// `["<token hex>", "production" | "development"]`, or empty when there is none yet.
    fn current_token(&self) -> Vec<String>;
}

struct ForeignUploader(Arc<dyn CloudUploader>);

#[async_trait::async_trait]
impl UploadTransport for ForeignUploader {
    async fn upload(
        &self,
        base_url: &str,
        token: &str,
        audio_path: &Path,
        request: &JobRequest,
        _on_progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<JobHandle, CloudError> {
        let request_json = serde_json::to_string(request).map_err(|e| CloudError::Service(e.to_string()))?;
        let path = audio_path.to_string_lossy().to_string();
        let answer = self
            .0
            .upload(
                path.clone(),
                base_url.to_string(),
                token.to_string(),
                skjald_core::cloud::client::client_header(),
                path,
                request_json,
            )
            .await
            .map_err(|e| CloudError::Service(e.to_string()))?;
        skjald_core::cloud::upload::interpret_answer(answer.status, answer.body.as_deref())
    }
}

impl seams::BackgroundUploads for ForeignUploader {
    fn configure_poll(&self, base_url: String, session_token: String, job_ids: Vec<String>) {
        self.0.configure_poll(base_url, session_token, job_ids);
    }

    fn cancel_upload<'a>(&'a self, key: &'a str) -> futures_util::future::BoxFuture<'a, ()> {
        Box::pin(async move { self.0.cancel(key.to_string()) })
    }

    fn adopt_upload<'a>(&'a self, key: &'a str) -> futures_util::future::BoxFuture<'a, seams::Adopted> {
        Box::pin(async move {
            match self.0.adopt(key.to_string()).await {
                CloudAdoption::Finished { answer } => match skjald_core::cloud::upload::interpret_answer(answer.status, answer.body.as_deref()) {
                    Ok(handle) => seams::Adopted::Job(handle.job_id),
                    Err(e) => seams::Adopted::Failed(e),
                },
                CloudAdoption::Failed { message } => seams::Adopted::Failed(CloudError::Service(message)),
                CloudAdoption::StillUploading => seams::Adopted::StillUploading,
                CloudAdoption::Lost => seams::Adopted::Lost,
            }
        })
    }
}

/// The service only accepts "development" and "production"; Apple's own word for the first is
/// "sandbox" in places, and an unknown or missing value means a store build.
fn normalize_apns_environment(raw: Option<&str>) -> String {
    match raw.map(|r| r.trim().to_ascii_lowercase()).as_deref() {
        Some("development") | Some("sandbox") => "development".to_string(),
        _ => "production".to_string(),
    }
}

struct ForeignPush(Arc<dyn CloudPushTokenProvider>);

impl seams::PushTokenProvider for ForeignPush {
    fn current_token(&self) -> Option<(String, String)> {
        let mut parts = self.0.current_token().into_iter();
        let token = parts.next().filter(|t| !t.is_empty())?;
        Some((token, normalize_apns_environment(parts.next().as_deref())))
    }
}

/// The app's version as the service sees it (`X-Skjald-Client: ios/<version>`): the 426 "update
/// Skjald" rule keys off it, so pass the app's `CFBundleShortVersionString`. Call once at launch.
#[uniffi::export]
pub fn cloud_set_client_version(version: String) {
    seams::set_client_version(&version);
}

/// Registers (or, with `None`, removes) the background uploader. Call once at launch.
#[uniffi::export]
pub fn cloud_set_uploader(uploader: Option<Arc<dyn CloudUploader>>) {
    match uploader {
        Some(u) => {
            let adapter = Arc::new(ForeignUploader(u));
            seams::set_upload_transport(Some(adapter.clone()));
            seams::set_background_uploads(Some(adapter));
        }
        None => {
            seams::set_upload_transport(None);
            seams::set_background_uploads(None);
        }
    }
}

#[uniffi::export]
pub fn cloud_set_push_token_provider(provider: Option<Arc<dyn CloudPushTokenProvider>>) {
    seams::set_push_token_provider(provider.map(|p| Arc::new(ForeignPush(p)) as Arc<dyn seams::PushTokenProvider>));
}

/// The events a cloud job emits, for a listener that wants to subscribe by name.
#[uniffi::export]
pub fn cloud_event_names() -> Vec<String> {
    [
        skjald_core::outcome::OUTCOME_WRITTEN,
        skjald_core::outcome::OUTCOME_FAILED,
        jobs::RETRANSCRIPTION_PROGRESS,
        jobs::RETRANSCRIPTION_COMPLETE,
        jobs::RETRANSCRIPTION_ERROR,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Whether the app is in front. The on-device model runs on the GPU, which iOS refuses a
/// backgrounded app, so writing an outcome with it waits until this says true.
#[uniffi::export]
pub fn cloud_set_app_foreground(foreground: bool) {
    skjald_core::foreground::set_foreground(foreground);
}

/// How long a cloud job for this much audio is expected to take (upload, transcription, write-up).
#[uniffi::export]
pub fn cloud_estimate_seconds(audio_seconds: f64) -> f64 {
    jobs::estimate_seconds(audio_seconds)
}

// ---------------------------------------------------------------------------------------------
// The calls
// ---------------------------------------------------------------------------------------------

fn failed(e: impl std::fmt::Display) -> SkjaldError {
    SkjaldError::Failed { message: e.to_string() }
}

fn job_env(core: &SkjaldCore) -> JobEnv {
    JobEnv::new(crate::outcome::outcome_env(core))
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// `GET /v1/me`, never an error: unreachable is `stale` with the last numbers, no session is
    /// signed out.
    pub async fn cloud_status(&self) -> CloudAccountStatus {
        account::status(&self.pool).await.into()
    }

    /// Developer setting: where the app talks to. An empty address goes back to the build's
    /// default. A token belongs to the service that issued it, so changing the address signs out.
    pub async fn cloud_set_service_url(&self, url: String) -> Result<CloudAccountStatus, SkjaldError> {
        account::set_service_url(&self.pool, &url).await.map_err(failed)?;
        Ok(account::status(&self.pool).await.into())
    }

    /// Connects with a service address and a pasted beta key (a "static" token: no account, no quota).
    pub async fn cloud_connect(&self, url: String, token: String) -> Result<CloudAccountStatus, SkjaldError> {
        run::set_static_connection(&self.pool, &url, &token).await.map_err(failed)?;
        Ok(account::status(&self.pool).await.into())
    }

    /// Forgets the connection on this device (the service address too). Cloud then resolves to
    /// Device. `cloud_delete_account` also asks the service to erase the account.
    pub async fn cloud_disconnect(&self) -> Result<(), SkjaldError> {
        run::clear_connection(&self.pool).await.map_err(failed)
    }

    /// After the native Sign in with Apple sheet.
    pub async fn cloud_sign_in_apple(
        &self,
        identity_token: String,
        raw_nonce: String,
        authorization_code: Option<String>,
    ) -> Result<CloudAccountStatus, SkjaldError> {
        account::sign_in_apple(&self.pool, &identity_token, &raw_nonce, authorization_code.as_deref())
            .await
            .map(Into::into)
            .map_err(failed)
    }

    /// Sign in with Google, step 1: the page to show in an `ASWebAuthenticationSession` (identity scopes only), with
    /// the scheme its redirect comes back on. Needs the build's Google client id (`calendar_set_client_ids`).
    pub fn cloud_google_begin_sign_in(&self) -> Result<crate::calendar::CalendarSignIn, SkjaldError> {
        let client_id = crate::calendar::google_client_id()
            .ok_or_else(|| failed("Sign in with Google isn't available in this version of Skjald.".to_string()))?;
        let request = skjald_core::cloud::google_sign_in::begin(&client_id, &skjald_core::calendar::Endpoints::default()).map_err(failed)?;
        Ok(crate::calendar::CalendarSignIn {
            flow_id: request.flow_id,
            auth_url: request.auth_url,
            callback_scheme: request.callback_scheme,
        })
    }

    /// Forgets a Google sign-in the person closed.
    pub fn cloud_google_cancel_sign_in(&self, flow_id: String) {
        skjald_core::cloud::google_sign_in::cancel(&flow_id);
    }

    /// Sign in with Google, step 2: the redirect URL the sheet returned.
    pub async fn cloud_google_complete_sign_in(&self, flow_id: String, callback_url: String) -> Result<CloudAccountStatus, SkjaldError> {
        let client_id = crate::calendar::google_client_id()
            .ok_or_else(|| failed("Sign in with Google isn't available in this version of Skjald.".to_string()))?;
        skjald_core::cloud::google_sign_in::complete(&self.pool, &skjald_core::calendar::Endpoints::default(), &client_id, &flow_id, &callback_url)
            .await
            .map(Into::into)
            .map_err(failed)
    }

    pub async fn cloud_email_start(&self, email: String) -> Result<(), SkjaldError> {
        account::email_start(&self.pool, &email).await.map_err(failed)
    }

    pub async fn cloud_email_verify(&self, email: String, code: String) -> Result<CloudAccountStatus, SkjaldError> {
        account::email_verify(&self.pool, &email, &code).await.map(Into::into).map_err(failed)
    }

    /// The APNs token arrived (or changed) after sign-in: send it to the service now. Best effort;
    /// does nothing without an account session.
    pub async fn cloud_register_push_token(&self) {
        account::register_push_token_now(&self.pool).await;
    }

    pub async fn cloud_sign_out(&self) {
        account::sign_out(&self.pool).await;
    }

    pub async fn cloud_delete_account(&self) -> CloudDeleteResult {
        let r = account::delete_account(&self.pool).await;
        CloudDeleteResult { service_deleted: r.service_deleted, message: r.message }
    }

    /// Hands the service a StoreKit 2 signed transaction (the JWS) to bind the purchase to the
    /// signed-in account.
    pub async fn cloud_register_entitlement(&self, signed_transaction: String) -> Result<CloudEntitlement, SkjaldError> {
        if signed_transaction.trim().is_empty() {
            return Err(failed("There is no purchase to register."));
        }
        account::register_entitlement(&self.pool, signed_transaction.trim())
            .await
            .map(|r| CloudEntitlement { tier: r.tier, expires_at: r.expires_at })
            .map_err(failed)
    }

    /// Hands the service the StoreKit 2 signed transaction (the JWS) of a bought top-up, so its hours land on the signed-in
    /// account's balance. Only after this returns without an error may the app finish the purchase.
    pub async fn cloud_register_topup(&self, signed_transaction: String) -> Result<CloudTopup, SkjaldError> {
        if signed_transaction.trim().is_empty() {
            return Err(failed("There is no purchase to register."));
        }
        account::register_topup(&self.pool, signed_transaction.trim())
            .await
            .map(|r| CloudTopup { hours: r.hours, credited: r.credited })
            .map_err(failed)
    }

    pub async fn cloud_process_on(&self) -> CloudProcessOn {
        processing::current(&self.pool).await.into()
    }

    /// `mode` is "device", "ask", "cloud" or "cloud_only". "ask" and "cloud" are refused until a service
    /// address and a token are stored (signed in); "cloud_only" is accepted before, for onboarding.
    pub async fn cloud_set_process_on(&self, mode: String) -> Result<CloudProcessOn, SkjaldError> {
        let mode = ProcessOn::from_word(&mode).ok_or_else(|| failed(format!("Unknown write-up mode: {mode}")))?;
        processing::set(&self.pool, mode).await.map(Into::into).map_err(failed)
    }

    /// Stores the answer for one meeting under "Ask each time": `true` is "Use Cloud for this one",
    /// `false` "Keep on phone". Call it before `write_outcome`.
    pub async fn cloud_set_meeting_choice(&self, meeting_id: String, cloud: bool) -> Result<(), SkjaldError> {
        processing::set_meeting_choice(&self.pool, &meeting_id, cloud).await.map_err(failed)
    }

    /// The answer stored on a meeting, `None` when it was not asked.
    pub async fn cloud_meeting_choice(&self, meeting_id: String) -> Option<bool> {
        processing::meeting_choice(&self.pool, &meeting_id).await
    }

    /// How many meetings Skjald Cloud processed since the first of this month (UTC).
    pub async fn cloud_meetings_this_month(&self) -> u64 {
        processing::cloud_meetings_this_month(&self.pool).await
    }

    /// Call before `recording_start`: when Skjald Cloud is chosen and connected the take is only
    /// recorded (no speech engine is needed or loaded) and its audio goes up when it is stopped
    /// (`recording-started` and `recording-stopped` then carry `"cloud": true`). Returns whether
    /// the next take is a cloud take. The `Processing` screen then follows the job through
    /// `retranscription-*` and `outcome-*` events.
    ///
    /// Also true for a Cloud-only person who is signed out, offline or without a plan, and for Cloud with no
    /// speech engine installed: the take is still only recorded, and Stop leaves it **waiting** on the device
    /// (`cloud_waiting_meetings`) until it can go. Nothing is uploaded or deleted by that.
    pub async fn cloud_arm_recording(&self) -> bool {
        let connected = skjald_core::cloud::run::processor_if_cloud(&self.pool).await.is_some();
        let cloud = connected || waiting::should_record_only(&self.pool, self.recording().has_transcriber()).await;
        self.recording().set_cloud_mode(cloud);
        cloud
    }

    /// Takes that wait for Skjald Cloud, oldest first, each with the reason ("offline", "no_plan", "quota",
    /// "server", "sign_in", "unknown"). The recordings are safe on the device.
    pub async fn cloud_waiting_meetings(&self) -> Vec<CloudWaitingMeeting> {
        waiting::list(&self.pool).await.into_iter().map(Into::into).collect()
    }

    /// The one retry entry point for takes that were never uploaded. Call it at launch ("launch"), when the
    /// app comes to the front ("foreground"), when the network changes ("network"), after sign-in
    /// ("signed_in") and after a plan change ("plan_changed"); "manual" tries everything. Idempotent: cheap
    /// when nothing waits, never uploads a take twice, never deletes anything. Takes already uploaded are
    /// `cloud_resume_pending`'s.
    pub async fn cloud_retry_waiting(&self, trigger: String) -> CloudRetryReport {
        let r = waiting::retry_waiting(&job_env(self), &self.pool, waiting::Trigger::from_word(&trigger)).await;
        CloudRetryReport { waiting: r.waiting as u64, started: r.started as u64, not_due: r.not_due as u64 }
    }

    /// "Download models to write it up on the phone": Cloud lets go of this take, which joins the takes
    /// waiting for the speech model (`onboarding_sessions_waiting_for_model`). The audio is not touched.
    pub async fn cloud_write_up_on_phone(&self, meeting_id: String) -> Result<(), SkjaldError> {
        waiting::write_up_on_phone(&self.pool, &meeting_id).await.map_err(failed)
    }

    /// Starts the cloud job for a saved meeting in the background: upload, wait, store the
    /// transcript, speakers and outcome, with `retranscription-*` and `outcome-*` events. `false`
    /// when one is already running. `language` is the transcription language (`None` detects).
    pub async fn cloud_start_job(
        &self,
        meeting_id: String,
        summary_language: Option<String>,
        language: Option<String>,
    ) -> Result<bool, SkjaldError> {
        jobs::start_job(&job_env(self), &self.pool, &meeting_id, summary_language, language).await.map_err(failed)
    }

    /// Stops the job: its upload, the service's work, and leaves the meeting with the reason
    /// "Cancelled". The audio stays on the device.
    pub async fn cloud_cancel_job(&self, meeting_id: String) -> Result<(), SkjaldError> {
        jobs::cancel_job(&job_env(self), &self.pool, &meeting_id).await.map_err(failed)
    }

    pub async fn cloud_poll_job(&self, meeting_id: String) -> CloudJobProgress {
        jobs::poll_job(&self.pool, &meeting_id).await.into()
    }

    /// Settles every job the service holds for this device (call at launch and when the app comes
    /// to the front).
    pub async fn cloud_resume_pending(&self) -> CloudResumeReport {
        let r = jobs::resume_pending(&job_env(self), &self.pool).await;
        CloudResumeReport {
            pending: r.pending as u64,
            finished: r.finished as u64,
            failed: r.failed as u64,
            still_running: r.still_running as u64,
        }
    }

    /// "Write it up again" in cloud mode: the stored transcript goes to the service and the outcome
    /// that comes back is stored. In the background; `false` when something already runs for it.
    pub async fn cloud_rewrite_outcome(
        &self,
        meeting_id: String,
        summary_language: Option<String>,
        language: Option<String>,
    ) -> Result<bool, SkjaldError> {
        jobs::rewrite_outcome(&job_env(self), &self.pool, &meeting_id, summary_language, language).await.map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn apns_environment_names_are_the_ones_the_service_accepts() {
        use super::normalize_apns_environment as n;
        assert_eq!(n(Some("development")), "development");
        assert_eq!(n(Some("sandbox")), "development");
        assert_eq!(n(Some(" Production ")), "production");
        assert_eq!(n(None), "production");
        assert_eq!(n(Some("something else")), "production");
    }
}
