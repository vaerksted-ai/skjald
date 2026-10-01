// NOTE: this file has not been compiled/exercised on macOS in this session (implemented on
// a Windows dev machine per the meeting-detector plan) - verify against a real build before
// relying on it.

use anyhow::{anyhow, Result};
use log::{info, warn};
use mac_notification_sys::{send_notification, MainButton, Notification, NotificationResponse};
use tauri::{AppHandle, Runtime};

use crate::audio::recording_commands::start_recording_with_meeting_and_platform;
use crate::database::repositories::recording_extras::CalendarEventLink;
use crate::meeting_detector::types::{DetectedMeeting, MeetingPlatform, TrackedRecording, TrackedRecordingState};

const RECORD_LABEL: &str = "Record";
const IGNORE_LABEL: &str = "Not now";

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
    show_banner(app, title, body, meeting.meeting_name, Some(meeting.platform), None, tracked_recording).await
}

/// The calendar reminder banner (design v5.1): "Standup starts in 5 minutes" with Record and
/// Not now. Works with the main window closed: Record starts the recording in the core, not
/// through the webview. `platform` is `None` for an event with no video link.
pub async fn show_calendar_reminder<R: Runtime>(
    app: AppHandle<R>,
    title: String,
    body: String,
    meeting_name: String,
    platform: Option<MeetingPlatform>,
    calendar_event: Option<CalendarEventLink>,
    tracked_recording: TrackedRecordingState,
) -> Result<()> {
    info!("Calendar reminder (macOS): \"{}\"", title);
    show_banner(app, title, body, meeting_name, platform, calendar_event, tracked_recording).await
}

async fn show_banner<R: Runtime>(
    app: AppHandle<R>,
    title: String,
    body: String,
    meeting_name: String,
    platform: Option<MeetingPlatform>,
    calendar_event: Option<CalendarEventLink>,
    tracked_recording: TrackedRecordingState,
) -> Result<()> {
    let notification_body = body.clone();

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
            Some(meeting_name.clone()),
            platform,
        )
        .await
        {
            Ok(()) => {
                // Link the take to the event it was started for (set after the start: a new
                // start clears it). The meeting name above is already the event's title.
                if calendar_event.is_some() {
                    crate::audio::recording_extras::set_calendar_event(calendar_event);
                }
                if let Some(platform) = platform {
                    *tracked_recording.lock().await = Some(TrackedRecording {
                        platform,
                        meeting_name,
                    });
                }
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
