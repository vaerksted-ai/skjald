//! In-house, iOS-only Tauri plugin. Compiled in only as an iOS-target dependency of the app
//! crate, like `tauri-plugin-recording-session`.
//!
//! The Apple Watch app records and queues audio; it never transcribes. It sends each finished
//! recording to the phone with `WCSession.transferFile`. This plugin is the phone's end:
//!
//! - `next_event`: blocks until a file has arrived (long-poll, like the recording-session
//!   plugin). The file has already been moved out of WatchConnectivity's temporary inbox into
//!   the app's own container, so it survives until the app has imported it.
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
