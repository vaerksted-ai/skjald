//! Detects when the user has joined a Zoom / Google Meet / Microsoft Teams call and
//! surfaces a native desktop notification with "Record" / "Ignore" buttons.
//!
//! - `types` / `signatures`: pure data + matching logic, no OS calls, unit-testable.
//! - `platform`: per-OS raw window enumeration (`RawWindowInfo`).
//! - `detector`: the stoppable background poller (`MeetingDetector`) tying the above
//!   together, mirroring `audio::device_monitor::AudioDeviceMonitor`'s shape.
//! - `notification`: per-OS native toast with real action buttons, bridging "Record"
//!   clicks back into `audio::recording_commands::start_recording_with_meeting_and_platform`.

mod detector;
// `pub(crate)` (rather than private) so `calendar_reminder` can reuse the native
// Record/Ignore notification code for a calendar-time-triggered meeting, not just a
// window-detected one - the notification fns only ever read `DetectedMeeting`'s two
// fields, no window-handle coupling.
pub(crate) mod notification;
mod platform;
mod signatures;
pub(crate) mod types;

use std::sync::Arc;

use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::Mutex;

pub use detector::MeetingDetector;
pub use types::MeetingPlatform;

/// Managed Tauri state wrapping the poller. Deliberately not generic over `R: Runtime` -
/// `MeetingDetector::start` takes the `AppHandle<R>` per-call instead, so one concrete
/// state type can be registered via `.manage(...)` regardless of which runtime callers
/// are monomorphized over (in practice always `tauri::Wry`).
pub type MeetingDetectorState = Arc<Mutex<MeetingDetector>>;

pub fn new_state() -> MeetingDetectorState {
    Arc::new(Mutex::new(MeetingDetector::new()))
}

/// Starts the background meeting-detection poller, if not already running.
pub async fn start<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<MeetingDetectorState>();
    let mut detector = state.lock().await;
    detector.start(app.clone());
}

/// Stops the background meeting-detection poller, if running.
pub async fn stop<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<MeetingDetectorState>();
    let mut detector = state.lock().await;
    detector.stop().await;
}
