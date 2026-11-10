//! In-house, iOS-only Tauri plugin. Compiled in only as an iOS-target
//! dependency of the app crate, like `tauri-plugin-web-auth`.
//!
//! Commands are called from the app's Rust code (`run_mobile_plugin`), never
//! from the webview, so there is no capability entry to maintain:
//! - `next_event`: blocks until the next native event (an audio-session
//!   interruption beginning or ending, or Stop tapped on the Live Activity).
//!   The app polls it from a dedicated thread and re-emits each event.
//! - `start_activity` / `update_activity` / `end_activity`: the recording Live
//!   Activity (timer + Stop on the lock screen and in the Dynamic Island).
//! - `begin_background_work` / `end_background_work`: a UIKit background task that
//!   keeps the app alive after Stop while the take is saved and diarized.
//! - `reactivate_audio_session`: `AVAudioSession.setActive(true)` before
//!   resuming after an interruption.
//! - `share_files`: the system share sheet for exported files.
//! - `broadcast_info` / `broadcast_present_picker`: other apps' audio through the ReplayKit
//!   broadcast extension (docs/IOS_SYSTEM_AUDIO.md).
//! - `generate` / `cancel_generate`: the on-device outcome model. Takes the
//!   llama-helper sidecar's JSON request and returns its JSON response; the
//!   work is done by the app target's `SkjaldLlamaGenerator` (llama.framework).

use serde::{Deserialize, Serialize};
use tauri::{
    plugin::{mobile::PluginInvokeError, Builder, PluginHandle, TauriPlugin},
    Manager, Runtime,
};

tauri::ios_plugin_binding!(init_plugin_recording_session);

pub struct RecordingSession<R: Runtime>(PluginHandle<R>);

#[cfg(target_os = "ios")]
extern "C" {
    /// `CloudUploader.swift`: recreates the background upload session and adds the
    /// `handleEventsForBackgroundURLSession` method to tao's `AppDelegate` class.
    fn skjald_cloud_upload_install();
    /// `CloudPush.swift`: adds the remote-notification methods to tao's `AppDelegate` class and
    /// registers the cloud-poll `BGAppRefreshTask` (both must happen before `UIApplicationMain`).
    fn skjald_cloud_push_install();
}

/// A native event. `kind` is `interruption_began`, `interruption_ended`
/// (with `should_resume`), `stop_requested`, `low_battery` (with `level`,
/// 0..1, sent once when the battery falls to 10% during a recording), or
/// `cloud_push_received` (with `job_id`: a push says a cloud job finished).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvent {
    pub kind: String,
    #[serde(default)]
    pub should_resume: bool,
    /// Battery level 0..1, on `low_battery` only.
    #[serde(default)]
    pub level: Option<f64>,
    /// The cloud job a `cloud_push_received` event is about, when the push said.
    #[serde(default)]
    pub job_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartActivityArgs {
    /// Milliseconds since the epoch when recording started, less paused time,
    /// so the widget's own timer counts the same active time as the app.
    started_at_ms: f64,
    title: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateActivityArgs {
    paused: bool,
    started_at_ms: f64,
    elapsed_seconds: f64,
}

#[derive(Serialize)]
struct KeepAwakeArgs {
    enabled: bool,
}

#[derive(Serialize)]
struct HapticArgs {
    kind: String,
}

#[derive(Serialize)]
struct ShareFilesArgs {
    paths: Vec<String>,
}

#[derive(Serialize)]
struct GenerateArgs {
    request: String,
    /// Names the request for `cancel_generate`.
    id: String,
}

#[derive(Serialize)]
struct CancelGenerateArgs {
    id: String,
}

#[derive(Deserialize)]
struct GenerateReply {
    response: String,
}

#[derive(Serialize)]
struct ProtectDataArgs {
    paths: Vec<String>,
    skip: Vec<String>,
}

/// What `protect_data` did. `mismatched` counts items whose class read back as
/// something else (a Simulator has no Data Protection).
#[derive(Debug, Clone, Deserialize)]
pub struct ProtectDataReport {
    pub total: u64,
    pub changed: u64,
    pub failed: u64,
    pub mismatched: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PasscodeReply {
    #[serde(default)]
    passcode_set: Option<bool>,
}

#[derive(Deserialize)]
struct Empty {}

/// What the native Sign in with Apple sheet returned: Apple's identity token (a JWT) and the raw
/// nonce whose SHA-256 hex Apple put in the token's `nonce` claim.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppleSignInReply {
    pub identity_token: String,
    pub raw_nonce: String,
    /// Apple's single-use authorization code; absent when Apple sent none. The service exchanges it for the refresh token it revokes on account deletion.
    #[serde(default)]
    pub authorization_code: Option<String>,
}

/// APNs state: `available` is false in a build without the Push Notifications capability (a free
/// Personal Team); `token` is empty until iOS has answered the first registration.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushStatus {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub environment: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PollConfigureArgs {
    base_url: String,
    token: String,
    job_ids: Vec<String>,
    client_header: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CloudStartArgs {
    key: String,
    base_url: String,
    token: String,
    audio_path: String,
    /// The `metadata` multipart field, already JSON.
    metadata: String,
    /// `X-Skjald-Client: ios/<version>`.
    client_header: String,
}

#[derive(Serialize)]
struct CloudKeyArgs {
    key: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CloudWaitArgs {
    key: String,
    after_seq: i64,
    timeout_ms: i64,
}

/// What the native uploader knows about one upload. `kind` is `uploading`, `finished`, `failed`,
/// `idle` (a `cloud_upload_wait` timed out with nothing new), `gone` or `cancelled`. On `finished`,
/// `http_status` and `response_body` are the service's answer; on `failed`, `error` and `retryable`
/// (iOS cancelled the transfer, e.g. a force quit: starting again is safe).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudUploadState {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub found: Option<bool>,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub audio_path: String,
    #[serde(default)]
    pub sent: u64,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub seq: i64,
    #[serde(default)]
    pub http_status: Option<u16>,
    #[serde(default)]
    pub response_body: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub retryable: bool,
}

/// Whether other apps' audio can be captured in this build (the ReplayKit broadcast extension is
/// embedded and the App Group container resolves), and where the extension's ring file is.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BroadcastInfo {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub ring_path: Option<String>,
}

#[derive(Deserialize)]
struct CloudListReply {
    #[serde(default)]
    entries: Vec<CloudUploadState>,
}

impl<R: Runtime> RecordingSession<R> {
    /// Blocks the calling thread until the next native event.
    pub fn next_event(&self) -> Result<SessionEvent, PluginInvokeError> {
        self.0.run_mobile_plugin::<SessionEvent>("nextEvent", ())
    }

    pub fn start_activity(&self, started_at_ms: f64, title: String) -> Result<(), PluginInvokeError> {
        self.0
            .run_mobile_plugin::<Empty>("startActivity", StartActivityArgs { started_at_ms, title })
            .map(|_| ())
    }

    pub fn update_activity(
        &self,
        paused: bool,
        started_at_ms: f64,
        elapsed_seconds: f64,
    ) -> Result<(), PluginInvokeError> {
        self.0
            .run_mobile_plugin::<Empty>(
                "updateActivity",
                UpdateActivityArgs { paused, started_at_ms, elapsed_seconds },
            )
            .map(|_| ())
    }

    pub fn end_activity(&self) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("endActivity", ()).map(|_| ())
    }

    /// Asks iOS for background time to finish a recording after Stop (saving, diarization).
    pub fn begin_background_work(&self) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("beginBackgroundWork", ()).map(|_| ())
    }

    /// Holds the screen's auto-lock off (`true`) or lets it go (`false`). Counted: every `true`
    /// needs its own `false`, and the lock only returns when none are outstanding.
    pub fn keep_awake(&self, enabled: bool) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("keepAwake", KeepAwakeArgs { enabled }).map(|_| ())
    }

    pub fn end_background_work(&self) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("endBackgroundWork", ()).map(|_| ())
    }

    pub fn reactivate_audio_session(&self) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("reactivateAudioSession", ()).map(|_| ())
    }

    /// Blocks the calling thread for the whole generation. `request` is the
    /// sidecar's `{"type":"generate",...}` JSON; the result is its response JSON.
    pub fn generate(&self, request: String, id: String) -> Result<String, PluginInvokeError> {
        self.0
            .run_mobile_plugin::<GenerateReply>("generate", GenerateArgs { request, id })
            .map(|r| r.response)
    }

    /// Stops the generation with this id, including one that has not started yet.
    pub fn cancel_generate(&self, id: String) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("cancelGenerate", CancelGenerateArgs { id }).map(|_| ())
    }

    /// Sets Data Protection class `completeUntilFirstUserAuthentication` on everything under
    /// `paths` (not descending into directories named in `skip`) and reads it back.
    pub fn protect_data(&self, paths: Vec<String>, skip: Vec<String>) -> Result<ProtectDataReport, PluginInvokeError> {
        self.0.run_mobile_plugin::<ProtectDataReport>("protectData", ProtectDataArgs { paths, skip })
    }

    /// `Some(true)` / `Some(false)` when iOS says whether a passcode is set, `None` when it cannot say.
    pub fn passcode_set(&self) -> Result<Option<bool>, PluginInvokeError> {
        self.0.run_mobile_plugin::<PasscodeReply>("passcodeStatus", ()).map(|r| r.passcode_set)
    }

    /// Starts (or attaches to) a background `URLSession` upload of `audio_path` for `key`. Returns
    /// once the system has the task; the transfer then continues with the app suspended.
    pub fn cloud_upload_start(
        &self,
        key: String,
        base_url: String,
        token: String,
        audio_path: String,
        metadata: String,
        client_header: String,
    ) -> Result<CloudUploadState, PluginInvokeError> {
        self.0.run_mobile_plugin::<CloudUploadState>(
            "cloudUploadStart",
            CloudStartArgs { key, base_url, token, audio_path, metadata, client_header },
        )
    }

    /// Blocks until the upload's `seq` passes `after_seq` or `timeout_ms` elapses (`kind: "idle"`).
    pub fn cloud_upload_wait(&self, key: String, after_seq: i64, timeout_ms: i64) -> Result<CloudUploadState, PluginInvokeError> {
        self.0.run_mobile_plugin::<CloudUploadState>("cloudUploadWait", CloudWaitArgs { key, after_seq, timeout_ms })
    }

    pub fn cloud_upload_cancel(&self, key: String) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("cloudUploadCancel", CloudKeyArgs { key }).map(|_| ())
    }

    /// `found: Some(false)` when nothing is held for `key`. A finished or failed upload is
    /// returned once and forgotten.
    pub fn cloud_upload_take(&self, key: String) -> Result<CloudUploadState, PluginInvokeError> {
        self.0.run_mobile_plugin::<CloudUploadState>("cloudUploadTake", CloudKeyArgs { key })
    }

    pub fn cloud_upload_list(&self) -> Result<Vec<CloudUploadState>, PluginInvokeError> {
        self.0.run_mobile_plugin::<CloudListReply>("cloudUploadList", ()).map(|r| r.entries)
    }

    /// The native Sign in with Apple sheet. Blocks until the person finishes it. A rejection
    /// carries code `cancelled`, `not_available` (no entitlement in this build) or `failed`.
    pub fn cloud_apple_sign_in(&self) -> Result<AppleSignInReply, PluginInvokeError> {
        self.0.run_mobile_plugin::<AppleSignInReply>("cloudAppleSignIn", ())
    }

    /// Registers for remote notifications (if this build can) and answers the stored token.
    pub fn cloud_push_status(&self) -> Result<PushStatus, PluginInvokeError> {
        self.0.run_mobile_plugin::<PushStatus>("cloudPushStatus", ())
    }

    /// Hands the background poll what it needs (token into the Keychain). An empty `token`
    /// switches it off and forgets the secrets.
    pub fn cloud_poll_configure(
        &self,
        base_url: String,
        token: String,
        job_ids: Vec<String>,
        client_header: String,
    ) -> Result<(), PluginInvokeError> {
        self.0
            .run_mobile_plugin::<Empty>("cloudPollConfigure", PollConfigureArgs { base_url, token, job_ids, client_header })
            .map(|_| ())
    }

    /// `available: false` in a build without the broadcast extension or the App Group.
    pub fn broadcast_info(&self) -> Result<BroadcastInfo, PluginInvokeError> {
        self.0.run_mobile_plugin::<BroadcastInfo>("broadcastInfo", ())
    }

    /// Shows the system's "Start Broadcast" sheet for Skjald's extension. The person still has to
    /// tap Start Broadcast; iOS offers no way around that.
    pub fn broadcast_present_picker(&self) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("broadcastPresentPicker", ()).map(|_| ())
    }

    /// Plays a haptic: `light`, `medium`, `soft`, `selection`, `success`, `warning` or `error`.
    pub fn haptic(&self, kind: String) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("haptic", HapticArgs { kind }).map(|_| ())
    }

    /// Presents the share sheet for exported files (Save to Files, Mail, AirDrop…).
    pub fn share_files(&self, paths: Vec<String>) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("shareFiles", ShareFilesArgs { paths }).map(|_| ())
    }
}

pub trait RecordingSessionExt<R: Runtime> {
    fn recording_session(&self) -> &RecordingSession<R>;
}

impl<R: Runtime, T: Manager<R>> RecordingSessionExt<R> for T {
    fn recording_session(&self) -> &RecordingSession<R> {
        self.state::<RecordingSession<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("recording-session")
        .setup(|app, api| {
            #[cfg(target_os = "ios")]
            unsafe {
                skjald_cloud_upload_install();
                skjald_cloud_push_install();
            }
            let handle = api.register_ios_plugin(init_plugin_recording_session)?;
            app.manage(RecordingSession(handle));
            Ok(())
        })
        .build()
}
