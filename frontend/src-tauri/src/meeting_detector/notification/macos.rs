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

/// How long an unanswered banner stays before it is withdrawn and its thread released.
const BANNER_TIMEOUT_SECS: f64 = 90.0;

/// `send_notification` keeps one delegate on the shared notification center, so two banners
/// at once would overwrite each other's. One at a time; the second waits here, asleep.
static BANNER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `send_notification` waits for the user by looping on
/// `[NSRunLoop runUntilDate:+0.1s]`. On a plain blocking-pool thread that run loop has no
/// sources, so `runUntilDate:` returns at once and the loop spins a core at 100% for as long
/// as the banner is unanswered. Giving the loop a timer makes each call really sleep for its
/// 0.1 s, and the same timer ends the wait after `BANNER_TIMEOUT_SECS`: it withdraws the
/// banner and tells the crate's delegate to stop waiting, so `send_notification` returns
/// (with no button pressed) instead of holding the thread for the life of the app.
///
/// Keep the returned timer alive until `send_notification` returns.
fn park_run_loop() -> core_foundation::runloop::CFRunLoopTimer {
    use core_foundation::date::CFAbsoluteTimeGetCurrent;
    use core_foundation::runloop::{kCFRunLoopDefaultMode, CFRunLoop, CFRunLoopTimer, CFRunLoopTimerRef};
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};

    extern "C" fn give_up(_: CFRunLoopTimerRef, _: *mut std::ffi::c_void) {
        let Some(class) = AnyClass::get(c"NSUserNotificationCenter") else { return };
        // SAFETY: plain Objective-C calls on the shared notification center, on the thread
        // that is inside `send_notification`; `keepRunning` is the crate's own BOOL property.
        unsafe {
            let center: *mut AnyObject = msg_send![class, defaultUserNotificationCenter];
            if center.is_null() {
                return;
            }
            let _: () = msg_send![center, removeAllDeliveredNotifications];
            let delegate: *mut AnyObject = msg_send![center, delegate];
            if !delegate.is_null() {
                let _: () = msg_send![delegate, setKeepRunning: Bool::NO];
            }
        }
    }

    // SAFETY: only reads the clock.
    let fire_at = unsafe { CFAbsoluteTimeGetCurrent() } + BANNER_TIMEOUT_SECS;
    let timer = CFRunLoopTimer::new(fire_at, 0.0, 0, 0, give_up, std::ptr::null_mut());
    // SAFETY: a constant CoreFoundation string.
    CFRunLoop::get_current().add_timer(&timer, unsafe { kCFRunLoopDefaultMode });
    timer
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

        let _one_at_a_time = BANNER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _keep_loop_parked = park_run_loop();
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
