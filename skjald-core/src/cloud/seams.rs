//! What the platform supplies to the cloud client.
//!
//! The iPhone uploads audio through a background `URLSession` so a transfer survives the app
//! being suspended, and hands the client the APNs token. Neither exists in this crate, so the host
//! registers them once at launch (the Tauri plugin does it on iOS; the SwiftUI app through
//! `skjald-ffi`'s `cloud.rs`). Unset, the client uploads in-process with reqwest and has no
//! push token.

use std::sync::{Arc, RwLock};

use super::client::UploadTransport;

/// The device's push token and its APNs environment (`"production"` / `"development"`, the two names
/// the service accepts), when the system has given one.
pub trait PushTokenProvider: Send + Sync {
    fn current_token(&self) -> Option<(String, String)>;
}

static TRANSPORT: RwLock<Option<Arc<dyn UploadTransport>>> = RwLock::new(None);
static PUSH: RwLock<Option<Arc<dyn PushTokenProvider>>> = RwLock::new(None);

/// Replaces the in-process uploader (iOS: the background URLSession). `None` restores it.
pub fn set_upload_transport(transport: Option<Arc<dyn UploadTransport>>) {
    *TRANSPORT.write().unwrap() = transport;
}

pub fn upload_transport() -> Option<Arc<dyn UploadTransport>> {
    TRANSPORT.read().unwrap().clone()
}

pub fn set_push_token_provider(provider: Option<Arc<dyn PushTokenProvider>>) {
    *PUSH.write().unwrap() = provider;
}

pub fn push_token() -> Option<(String, String)> {
    PUSH.read().unwrap().as_ref().and_then(|p| p.current_token())
}

static VERSION: RwLock<Option<String>> = RwLock::new(None);

/// The app's version, as `X-Skjald-Client` reports it (`ios/<version>`). The service answers 426
/// to a version it no longer accepts, so this must be the app's (the Tauri crate's or the Xcode
/// project's), not this crate's. Call once at launch.
pub fn set_client_version(version: &str) {
    *VERSION.write().unwrap() = Some(version.to_string());
}

pub fn client_version() -> String {
    VERSION.read().unwrap().clone().unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

// --- Background uploads (iOS) ------------------------------------------------------------

/// What became of an upload that has no job id yet (the app was away while it ran).
#[derive(Debug)]
pub enum Adopted {
    /// The upload finished while the app was away: this is the job.
    Job(String),
    Failed(super::processing::CloudError),
    StillUploading,
    /// Nothing says it reached the service (the app died mid-upload).
    Lost,
}

/// The native layer that owns the background `URLSession` and the push-woken poll.
pub trait BackgroundUploads: Send + Sync {
    /// The ids the service holds for this device, so a push or a background task can look at them
    /// while the app is away.
    fn configure_poll(&self, base_url: String, session_token: String, job_ids: Vec<String>);
    /// Stops the transfer for this upload key (the audio file path) and forgets its body file.
    fn cancel_upload<'a>(&'a self, key: &'a str) -> futures_util::future::BoxFuture<'a, ()>;
    /// What happened to an upload after a relaunch.
    fn adopt_upload<'a>(&'a self, key: &'a str) -> futures_util::future::BoxFuture<'a, Adopted>;
}

static UPLOADS: RwLock<Option<Arc<dyn BackgroundUploads>>> = RwLock::new(None);

pub fn set_background_uploads(uploads: Option<Arc<dyn BackgroundUploads>>) {
    *UPLOADS.write().unwrap() = uploads;
}

pub fn background_uploads() -> Option<Arc<dyn BackgroundUploads>> {
    UPLOADS.read().unwrap().clone()
}

// --- Language preference -----------------------------------------------------------------

type LanguageFn = Arc<dyn Fn() -> Option<String> + Send + Sync>;
static LANGUAGE: RwLock<Option<LanguageFn>> = RwLock::new(None);

/// The transcription language the person picked for this install ("auto" or a code), for a job that
/// is not told one. The Tauri app keeps it in memory (`set_language_preference`); a host with none
/// leaves this unset and the job detects the language.
pub fn set_language_preference(provider: Option<LanguageFn>) {
    *LANGUAGE.write().unwrap() = provider;
}

pub fn language_preference() -> Option<String> {
    LANGUAGE.read().unwrap().as_ref().and_then(|f| f())
}
