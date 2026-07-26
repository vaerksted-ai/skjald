use anyhow::{anyhow, Result};
use log::{info, warn};
use tauri::{AppHandle, Runtime};
use tauri_winrt_notification::Toast;

use crate::audio::recording_commands::start_recording_with_meeting_and_platform;
use crate::meeting_detector::types::{DetectedMeeting, TrackedRecording, TrackedRecordingState};

const ACTION_RECORD: &str = "record";
const ACTION_IGNORE: &str = "ignore";

/// Shows a native Windows toast with independently-clickable "Record"/"Ignore" buttons.
///
/// `on_activated` fires synchronously on a COM callback thread (not the tokio runtime), so
/// the "Record" branch bridges into async code via `tauri::async_runtime::spawn` rather
/// than awaiting inline - `.show()` itself is non-blocking/event-driven.
///
/// NOTE: uses `Toast::POWERSHELL_APP_ID` as a placeholder AppUserModelID, so toasts
/// currently show PowerShell's name/icon until a real AUMID is registered via the
/// installer/shortcut (accepted v1 limitation, see the meeting-detector plan).
pub async fn show_meeting_notification<R: Runtime>(
    app: AppHandle<R>,
    meeting: DetectedMeeting,
    tracked_recording: TrackedRecordingState,
) -> Result<()> {
    info!(
        "Meeting detector (Windows): showing notification for {} meeting \"{}\"",
        meeting.platform.label(),
        meeting.meeting_name
    );

    let meeting_name = meeting.meeting_name.clone();
    let title = format!("{} meeting detected", meeting.platform.label());
    let platform = meeting.platform;

    Toast::new(Toast::POWERSHELL_APP_ID)
        .title(&title)
        .text1(&meeting_name)
        .add_button("Record", ACTION_RECORD)
        .add_button("Ignore", ACTION_IGNORE)
        .on_activated(move |action| {
            if action.as_deref() == Some(ACTION_RECORD) {
                let app = app.clone();
                let meeting_name = meeting_name.clone();
                let tracked_recording = tracked_recording.clone();
                tauri::async_runtime::spawn(async move {
                    let meeting_name_for_tracking = meeting_name.clone();
                    match start_recording_with_meeting_and_platform(
                        app,
                        Some(meeting_name),
                        Some(platform),
                    )
                    .await
                    {
                        Ok(()) => {
                            *tracked_recording.lock().await = Some(TrackedRecording {
                                platform,
                                meeting_name: meeting_name_for_tracking,
                            });
                        }
                        Err(e) => {
                            warn!(
                                "Meeting detector: failed to start recording from notification: {}",
                                e
                            );
                        }
                    }
                });
            }
            Ok(())
        })
        .show()
        .map_err(|e| anyhow!("Failed to show Windows meeting notification: {:?}", e))
}
