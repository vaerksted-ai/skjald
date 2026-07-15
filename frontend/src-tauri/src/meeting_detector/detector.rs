use std::sync::Arc;
use std::time::Duration;

use log::{debug, info, warn};
use tauri::{AppHandle, Runtime};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::audio::recording_commands;
use crate::meeting_detector::notification;
use crate::meeting_detector::platform;
use crate::meeting_detector::signatures;
use crate::meeting_detector::types::{DetectedMeeting, WindowId};

const POLL_INTERVAL: Duration = Duration::from_secs(5);

/// Consecutive poll cycles with no signature match before the dedup key is cleared, so a
/// notification can fire again for a *new* instance of the same meeting window. Hysteresis
/// against one flaky enumeration cycle causing a spurious duplicate notification.
const MISS_THRESHOLD: u32 = 2;

/// Background poller that watches for known meeting-app windows and fires a notification
/// the first time one appears. Mirrors `audio::device_monitor::AudioDeviceMonitor`'s
/// stoppable-poller shape: a `JoinHandle` for the running loop plus an `Arc<Notify>` used
/// to signal it to stop.
pub struct MeetingDetector {
    monitor_handle: Option<JoinHandle<()>>,
    stop_signal: Arc<Notify>,
}

impl MeetingDetector {
    pub fn new() -> Self {
        Self {
            monitor_handle: None,
            stop_signal: Arc::new(Notify::new()),
        }
    }

    pub fn start<R: Runtime>(&mut self, app: AppHandle<R>) {
        if self.monitor_handle.is_some() {
            debug!("Meeting detector already running");
            return;
        }

        let stop_signal = self.stop_signal.clone();
        self.monitor_handle = Some(tokio::spawn(async move {
            monitor_loop(app, stop_signal).await;
        }));
        info!("✅ Meeting detector started");
    }

    pub async fn stop(&mut self) {
        let Some(handle) = self.monitor_handle.take() else {
            return;
        };
        self.stop_signal.notify_one();
        let _ = handle.await;
        info!("Meeting detector stopped");
    }
}

impl Default for MeetingDetector {
    fn default() -> Self {
        Self::new()
    }
}

async fn monitor_loop<R: Runtime>(app: AppHandle<R>, stop_signal: Arc<Notify>) {
    let mut last_notified: Option<WindowId> = None;
    let mut consecutive_misses: u32 = 0;
    let mut warned_degraded_titles = false;

    loop {
        tokio::select! {
            _ = stop_signal.notified() => {
                info!("Meeting detector received stop signal");
                break;
            }
            _ = tokio::time::sleep(POLL_INTERVAL) => {}
        }

        // Never notify while already recording - the user is already in a recording
        // session, prompting them again would just be noise.
        if recording_commands::is_recording().await {
            continue;
        }

        let windows = match platform::enumerate_windows() {
            Ok(windows) => windows,
            Err(e) => {
                warn!("Meeting detector: failed to enumerate windows: {}", e);
                continue;
            }
        };

        if !warned_degraded_titles && signatures::degraded_title_access(&windows) {
            warn!(
                "Meeting detector: window titles are unavailable (likely missing Screen \
                 Recording permission) - Google Meet detection is disabled this session; \
                 Zoom/Teams will still be detected by app name"
            );
            warned_degraded_titles = true;
        }

        let matched = windows
            .iter()
            .find_map(|window| signatures::match_window(window).map(|platform| (window, platform)));

        let Some((window, matched_platform)) = matched else {
            consecutive_misses += 1;
            if consecutive_misses >= MISS_THRESHOLD {
                last_notified = None;
            }
            continue;
        };

        consecutive_misses = 0;

        if last_notified == Some(window.window_id) {
            continue;
        }
        last_notified = Some(window.window_id);

        let detected = DetectedMeeting {
            window_id: window.window_id,
            platform: matched_platform,
            meeting_name: signatures::extract_meeting_name(window, matched_platform),
        };

        info!(
            "Meeting detector: detected {} meeting - \"{}\"",
            detected.platform.label(),
            detected.meeting_name
        );

        // Never await the (possibly blocking, on macOS) notification call inline - a slow
        // notification must not stall the poll loop.
        let app_for_notification = app.clone();
        tokio::spawn(async move {
            if let Err(e) =
                notification::show_meeting_notification(app_for_notification, detected).await
            {
                warn!("Meeting detector: failed to show notification: {}", e);
            }
        });
    }
}
