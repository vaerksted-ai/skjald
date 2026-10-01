//! In-house, iOS-only Tauri plugin. Compiled in only as an iOS-target dependency of the app
//! crate, like `tauri-plugin-recording-session`.
//!
//! The Apple Watch app records and queues audio; it never transcribes. It sends each finished
//! recording to the phone with `WCSession.transferFile`. This plugin is the phone's end:
//!
//! - `next_event`: blocks until a file has arrived (long-poll, like the recording-session
//!   plugin). The file has already been moved out of WatchConnectivity's temporary inbox into
//!   the app's own container, so it survives until the app has imported it.
//! - `status`, `set_context`, `consent_progress`, `notify_outcome_ready`: the settings channel
//!   and the two small conversations (participant card, write-up finished) with the watch.
//! - `acknowledge`: tells the watch the recording was imported (by id), so it may delete its
//!   copy. Until then the watch keeps the file queued.
//!
//! Commands are called from the app's Rust code, never from the webview, so there is no
//! capability entry to maintain.

use serde::{Deserialize, Serialize};
use tauri::{
    plugin::{mobile::PluginInvokeError, Builder, PluginHandle, TauriPlugin},
    Manager, Runtime,
};

tauri::ios_plugin_binding!(init_plugin_watch_capture);

pub struct WatchCapture<R: Runtime>(PluginHandle<R>);

/// One recording the watch has sent. `kind` is `file_received`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchEvent {
    pub kind: String,
    /// The watch's id for the recording: what `acknowledge` takes, and what makes a retried
    /// transfer a no-op.
    #[serde(default)]
    pub id: String,
    /// Absolute path of the AAC file inside the app container.
    #[serde(default)]
    pub path: String,
    /// When the recording started, milliseconds since the epoch.
    #[serde(default)]
    pub started_at_ms: f64,
    /// Length of the recording in seconds, as the watch measured it.
    #[serde(default)]
    pub duration_seconds: f64,
    /// Moments the wearer marked, in seconds from the start.
    #[serde(default)]
    pub markers_seconds: Vec<f64>,
    /// `file_received`: the consent card request this recording was started after, if any.
    #[serde(default)]
    pub consent_request_id: String,
    /// `file_received`: when the wearer said or confirmed the announcement (ms since the epoch); 0 if not.
    #[serde(default)]
    pub announced_at_ms: f64,
    #[serde(default)]
    pub announce_line: String,
    /// `consent_requested` / `consent_cancelled`: the watch's id for the card.
    #[serde(default)]
    pub request_id: String,
    /// `open_session`: the session the wearer tapped "Open on iPhone" for.
    #[serde(default)]
    pub meeting_id: String,
}

/// Settings > Apple Watch: what the phone knows about the watch right now.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WatchStatus {
    #[serde(default)]
    pub supported: bool,
    /// A watch is paired with this phone.
    #[serde(default)]
    pub paired: bool,
    /// The Skjald watch app is installed on it.
    #[serde(default)]
    pub installed: bool,
    /// The watch app is running and in range now.
    #[serde(default)]
    pub reachable: bool,
    /// Recordings that arrived here and are not imported yet.
    #[serde(default)]
    pub pending_count: u32,
    /// Recordings still on the watch (what it last said).
    #[serde(default)]
    pub watch_queue_count: u32,
    #[serde(default)]
    pub watch_queue_bytes: u64,
}

/// Settings the watch needs; absent fields are left as they were. An empty `next_title` clears
/// the next meeting.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchContext {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announce: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announce_line: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_reminders: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_from_watch: Option<bool>,
    /// `device` | `cloud`: what really happens to the audio.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_start_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_place: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConsentProgressArgs {
    request_id: String,
    agreed: u32,
    total: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OutcomeReadyArgs {
    watch_id: String,
    meeting_id: String,
    title: String,
}

#[derive(Serialize)]
struct AcknowledgeArgs {
    id: String,
}

#[derive(Deserialize)]
struct Empty {}

impl<R: Runtime> WatchCapture<R> {
    /// Blocks the calling thread until the next event.
    pub fn next_event(&self) -> Result<WatchEvent, PluginInvokeError> {
        self.0.run_mobile_plugin::<WatchEvent>("nextEvent", ())
    }

    pub fn status(&self) -> Result<WatchStatus, PluginInvokeError> {
        self.0.run_mobile_plugin::<WatchStatus>("status", ())
    }

    /// Sends settings to the watch (application context: the latest state, not a history).
    pub fn set_context(&self, context: &WatchContext) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Empty>("setContext", context).map(|_| ())
    }

    /// "n of m agreed" for the watch's consent screen.
    pub fn consent_progress(&self, request_id: String, agreed: u32, total: u32) -> Result<(), PluginInvokeError> {
        self.0
            .run_mobile_plugin::<Empty>("consentProgress", ConsentProgressArgs { request_id, agreed, total })
            .map(|_| ())
    }

    /// The write-up of watch recording `watch_id` is finished.
    pub fn notify_outcome_ready(&self, watch_id: String, meeting_id: String, title: String) -> Result<(), PluginInvokeError> {
        self.0
            .run_mobile_plugin::<Empty>("notifyOutcomeReady", OutcomeReadyArgs { watch_id, meeting_id, title })
            .map(|_| ())
    }

    /// The recording `id` is safely imported: the watch may delete its copy.
    pub fn acknowledge(&self, id: String) -> Result<(), PluginInvokeError> {
        self.0
            .run_mobile_plugin::<Empty>("acknowledge", AcknowledgeArgs { id })
            .map(|_| ())
    }
}

pub trait WatchCaptureExt<R: Runtime> {
    fn watch_capture(&self) -> &WatchCapture<R>;
}

impl<R: Runtime, T: Manager<R>> WatchCaptureExt<R> for T {
    fn watch_capture(&self) -> &WatchCapture<R> {
        self.state::<WatchCapture<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("watch-capture")
        .setup(|app, api| {
            let handle = api.register_ios_plugin(init_plugin_watch_capture)?;
            app.manage(WatchCapture(handle));
            Ok(())
        })
        .build()
}
