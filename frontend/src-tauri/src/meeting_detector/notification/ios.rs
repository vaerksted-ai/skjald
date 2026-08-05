use anyhow::Result;
use log::debug;
use tauri::{AppHandle, Runtime};

use crate::meeting_detector::types::{DetectedMeeting, TrackedRecordingState};

/// `platform::ios::enumerate_windows` never returns any windows, so this is unreachable
/// in practice - kept only so the `cfg` matrix stays buildable.
pub async fn show_meeting_notification<R: Runtime>(
    _app: AppHandle<R>,
    meeting: DetectedMeeting,
    _tracked_recording: TrackedRecordingState,
) -> Result<()> {
    debug!(
        "Meeting notifications are not implemented on iOS (detected: {})",
        meeting.platform.label()
    );
    Ok(())
}
