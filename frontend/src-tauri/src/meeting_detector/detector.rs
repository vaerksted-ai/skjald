use std::sync::Arc;
use std::time::Duration;

use log::{debug, info, warn};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::{Mutex, Notify};
use tokio::task::JoinHandle;

use crate::audio::recording_commands;
use crate::meeting_detector::notification;
use crate::meeting_detector::platform;
use crate::meeting_detector::signatures;
use crate::meeting_detector::types::{DetectedMeeting, MeetingPlatform, TrackedRecordingState};

const POLL_INTERVAL: Duration = Duration::from_secs(5);

/// Consecutive poll cycles with no signature match before the dedup key is cleared, so a
/// notification can fire again for a *new* instance of the same meeting window. Hysteresis
/// against one flaky enumeration cycle causing a spurious duplicate notification.
const MISS_THRESHOLD: u32 = 2;

/// Consecutive poll cycles where a tracked auto-started recording's meeting window no
/// longer matches before the recording is auto-stopped. Higher than `MISS_THRESHOLD` -
/// cutting a call short is far more consequential than re-showing a notification, so it's
/// worth extra hysteresis against one flaky enumeration cycle or a momentary tab switch.
const STOP_MISS_THRESHOLD: u32 = 3;

/// Background poller that watches for known meeting-app windows and fires a notification
/// the first time one appears. Mirrors `audio::device_monitor::AudioDeviceMonitor`'s
/// stoppable-poller shape: a `JoinHandle` for the running loop plus an `Arc<Notify>` used
/// to signal it to stop.
pub struct MeetingDetector {
    monitor_handle: Option<JoinHandle<()>>,
    stop_signal: Arc<Notify>,
    tracked_recording: TrackedRecordingState,
}

impl MeetingDetector {
    pub fn new() -> Self {
        Self {
            monitor_handle: None,
            stop_signal: Arc::new(Notify::new()),
            tracked_recording: Arc::new(Mutex::new(None)),
        }
    }

    pub fn start<R: Runtime>(&mut self, app: AppHandle<R>) {
        if self.monitor_handle.is_some() {
            debug!("Meeting detector already running");
            return;
        }

        let stop_signal = self.stop_signal.clone();
        let tracked_recording = self.tracked_recording.clone();
        self.monitor_handle = Some(tokio::spawn(async move {
            monitor_loop(app, stop_signal, tracked_recording).await;
        }));
        info!("✅ Meeting detector started");
    }

    pub async fn stop(&mut self) {
        let Some(handle) = self.monitor_handle.take() else {
            return;
        };
        self.stop_signal.notify_one();
        let _ = handle.await;
        *self.tracked_recording.lock().await = None;
        info!("Meeting detector stopped");
    }
}

impl Default for MeetingDetector {
    fn default() -> Self {
        Self::new()
    }
}

async fn monitor_loop<R: Runtime>(
    app: AppHandle<R>,
    stop_signal: Arc<Notify>,
    tracked_recording: TrackedRecordingState,
) {
    let mut last_notified: Option<(MeetingPlatform, String)> = None;
    let mut consecutive_misses: u32 = 0;
    let mut stop_misses: u32 = 0;
    let mut warned_degraded_titles = false;

    loop {
        tokio::select! {
            _ = stop_signal.notified() => {
                info!("Meeting detector received stop signal");
                break;
            }
            _ = tokio::time::sleep(POLL_INTERVAL) => {}
        }

        if recording_commands::is_recording().await {
            let active = tracked_recording.lock().await.clone();
            let Some(active) = active else {
                // Recording is active but wasn't started from an auto-detect notification -
                // never touch a manually/tray-started recording.
                continue;
            };

            let windows = match platform::enumerate_windows() {
                Ok(windows) => windows,
                Err(e) => {
                    warn!(
                        "Meeting detector: failed to enumerate windows while watching for \
                         meeting end: {}",
                        e
                    );
                    continue;
                }
            };

            let still_in_meeting = windows.iter().any(|window| {
                signatures::match_window(window) == Some(active.platform)
                    && signatures::extract_meeting_name(window, active.platform) == active.meeting_name
            });

            if still_in_meeting {
                stop_misses = 0;
                continue;
            }

            stop_misses += 1;
            // Diagnostic only (RUST_LOG=debug): shows every window belonging to the same
            // owner as the tracked meeting, even ones that didn't match, so a title/owner
            // change can be told apart from the window truly disappearing.
            let same_owner_windows: Vec<(Option<&str>, Option<&str>)> = windows
                .iter()
                .filter(|w| signatures::owner_matches(w, active.platform))
                .map(|w| (w.process_or_owner_name.as_deref(), w.title.as_deref()))
                .collect();
            debug!(
                "Meeting detector: stop-check miss {}/{} for {} \"{}\" - same-owner windows: {:?}",
                stop_misses,
                STOP_MISS_THRESHOLD,
                active.platform.label(),
                active.meeting_name,
                same_owner_windows
            );
            if stop_misses < STOP_MISS_THRESHOLD {
                continue;
            }

            info!(
                "Meeting detector: {} meeting window closed - auto-stopping recording",
                active.platform.label()
            );
            stop_misses = 0;
            *tracked_recording.lock().await = None;
            stop_active_recording(&app).await;
            continue;
        }

        // Not recording - drop any stale tracked-recording state (e.g. the user stopped it
        // manually via the UI/tray) so the next auto-started recording starts clean.
        *tracked_recording.lock().await = None;
        stop_misses = 0;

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

        // Temporary diagnostic (RUST_LOG=debug) for tuning Teams' signature: Teams currently
        // matches on owner name alone (see signatures.rs), so - like Zoom before it - it likely
        // over-fires outside an actual call. Logging every Teams-owned window's title on every
        // poll captures the idle-vs-in-call title difference needed to tighten the rule, without
        // guessing at unverified Teams client internals.
        let teams_titles: Vec<Option<&str>> = windows
            .iter()
            .filter(|w| {
                w.process_or_owner_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains("teams")
            })
            .map(|w| w.title.as_deref())
            .collect();
        if !teams_titles.is_empty() {
            debug!("Meeting detector: Teams-owned window titles this cycle: {:?}", teams_titles);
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

        let meeting_name = signatures::extract_meeting_name(window, matched_platform);
        let identity = (matched_platform, meeting_name.clone());
        debug!(
            "Meeting detector: match this cycle - identity={:?}, last_notified={:?}",
            identity, last_notified
        );
        if last_notified.as_ref() == Some(&identity) {
            continue;
        }
        last_notified = Some(identity);

        let detected = DetectedMeeting {
            platform: matched_platform,
            meeting_name,
        };

        info!(
            "Meeting detector: detected {} meeting - \"{}\"",
            detected.platform.label(),
            detected.meeting_name
        );

        // Never await the (possibly blocking, on macOS) notification call inline - a slow
        // notification must not stall the poll loop.
        let app_for_notification = app.clone();
        let tracked_recording_for_notification = tracked_recording.clone();
        tokio::spawn(async move {
            if let Err(e) = notification::show_meeting_notification(
                app_for_notification,
                detected,
                tracked_recording_for_notification,
            )
            .await
            {
                warn!("Meeting detector: failed to show notification: {}", e);
            }
        });
    }
}

/// Stops the current recording the same way the tray's stop button does (see
/// `tray::stop_recording_handler`): generate a timestamped save path, call through to
/// `recording_commands::stop_recording`, then emit `recording-stop-complete` so the
/// frontend runs its normal post-processing (DB save, summary generation, navigation)
/// exactly as it would for a manually-stopped recording.
async fn stop_active_recording<R: Runtime>(app: &AppHandle<R>) {
    let data_dir = match app.path().app_data_dir() {
        Ok(dir) => dir,
        Err(e) => {
            warn!(
                "Meeting detector: failed to resolve app data dir for auto-stop: {}",
                e
            );
            return;
        }
    };
    let timestamp = chrono::Local::now().format("%Y-%m-%dT%H-%M-%S").to_string();
    let save_path = data_dir.join(format!("recording-{}.wav", timestamp));

    let result = recording_commands::stop_recording(
        app.clone(),
        recording_commands::RecordingArgs {
            save_path: save_path.to_string_lossy().to_string(),
        },
    )
    .await;

    match result {
        Ok(()) => {
            info!("Meeting detector: recording auto-stopped successfully");
            if let Err(e) = app.emit("recording-stop-complete", true) {
                warn!(
                    "Meeting detector: failed to emit recording-stop-complete: {}",
                    e
                );
            }
        }
        Err(e) => {
            warn!("Meeting detector: failed to auto-stop recording: {}", e);
        }
    }
}
