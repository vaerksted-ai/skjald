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

/// A native event. `kind` is `interruption_began`, `interruption_ended`
/// (with `should_resume`), `stop_requested`, or `low_battery` (with `level`,
/// 0..1, sent once when the battery falls to 10% during a recording).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvent {
    pub kind: String,
    #[serde(default)]
    pub should_resume: bool,
    /// Battery level 0..1, on `low_battery` only.
    #[serde(default)]
    pub level: Option<f64>,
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
            let handle = api.register_ios_plugin(init_plugin_recording_session)?;
            app.manage(RecordingSession(handle));
            Ok(())
        })
        .build()
}
