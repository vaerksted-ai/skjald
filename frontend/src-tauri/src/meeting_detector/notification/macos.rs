// NOTE: this file has not been compiled/exercised on macOS in this session (implemented on
// a Windows dev machine per the meeting-detector plan) - verify against a real build before
// relying on it.

use anyhow::{anyhow, Result};
use log::{info, warn};
use mac_notification_sys::{send_notification, MainButton, Notification, NotificationResponse};
use tauri::{AppHandle, Runtime};

use crate::audio::recording_commands::start_recording_with_meeting_and_platform;
use crate::meeting_detector::types::{DetectedMeeting, TrackedRecording, TrackedRecordingState};

const RECORD_LABEL: &str = "Record";
const IGNORE_LABEL: &str = "Ignore";

/// Shows a native macOS notification with two independently-clickable buttons via
/// `MainButton::SingleAction` + `.close_button` (NOT `MainButton::DropdownActions`, which
/// collapses into a single button that reveals a menu instead of two real buttons).
///
/// `mac_notification_sys::send_notification` blocks the calling thread until the user
/// interacts with (or dismisses) the notification, so it runs inside
/// `tokio::task::spawn_blocking` rather than being awaited directly on the async runtime.
///
/// Uses the deprecated `NSUserNotification` API under the hood (deprecated by Apple since
/// 10.14, no committed removal date) - an accepted v1 limitation, see the meeting-detector
/// plan.
pub async fn show_meeting_notification<R: Runtime>(
    app: AppHandle<R>,
    meeting: DetectedMeeting,
    tracked_recording: TrackedRecordingState,
) -> Result<()> {
    info!(
        "Meeting detector (macOS): showing notification for {} meeting \"{}\"",
        meeting.platform.label(),
        meeting.meeting_name
    );

    let title = format!("{} meeting detected", meeting.platform.label());
    let body = meeting.meeting_name.clone();
    let notification_body = body.clone();
    let platform = meeting.platform;

    let response = tokio::task::spawn_blocking(move || {
        let mut notification = Notification::new();
        notification.main_button(MainButton::SingleAction(RECORD_LABEL));
        notification.close_button(IGNORE_LABEL);

        send_notification(&title, None, &notification_body, Some(&notification))
    })
    .await
    .map_err(|e| anyhow!("Meeting notification task panicked: {}", e))?
    .map_err(|e| anyhow!("Failed to show macOS meeting notification: {:?}", e))?;

    let clicked_record = matches!(
        &response,
        NotificationResponse::ActionButton(label) if label == RECORD_LABEL
    );

    if clicked_record {
        match start_recording_with_meeting_and_platform(
            app,
            Some(meeting.meeting_name),
            Some(platform),
        )
        .await
        {
            Ok(()) => {
                *tracked_recording.lock().await = Some(TrackedRecording {
                    platform,
                    meeting_name: body,
                });
            }
            Err(e) => {
                warn!(
                    "Meeting detector: failed to start recording from notification: {}",
                    e
                );
            }
        }
    }

    Ok(())
}
