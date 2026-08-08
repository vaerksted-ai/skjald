use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use log::{info, warn};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::Mutex;

use crate::calendar::commands as google_calendar;
use crate::calendar::microsoft_commands as microsoft_calendar;
use crate::meeting_detector::notification::show_meeting_notification;
use crate::meeting_detector::types::{DetectedMeeting, MeetingPlatform};
use crate::notifications::settings::ConsentManager;
use crate::state::AppState;

const POLL_INTERVAL: Duration = Duration::from_secs(60);

/// How many upcoming events to request from each provider per cycle. Generous relative to
/// the home page's own `UPCOMING_EVENTS_LIMIT` (3) since a reminder must never miss an
/// imminent event just because a user has several other meetings later in the fetch window.
const FETCH_LIMIT: usize = 20;

/// Drop dedup keys for events further in the past than this, each cycle, so
/// `already_notified` doesn't grow unbounded across a long-running session.
const DEDUP_RETENTION: ChronoDuration = ChronoDuration::days(1);

/// One event, normalized from either Google's or Microsoft's `UpcomingCalendarEvent` - two
/// structurally-identical but distinct types, one per provider module - and filtered down to
/// only those actually carrying a joinable meeting link.
struct PendingEvent {
    summary: String,
    start: DateTime<Utc>,
    meeting_link: String,
}

/// A reminder already fired this run, so it isn't repeated on the next poll cycle. Keyed by
/// (event start timestamp, minutes-before-start bucket) rather than an event id - neither
/// provider's `UpcomingCalendarEvent` carries a stable id today, and a start timestamp is
/// unique enough in practice for a dedup key that only needs to survive one process lifetime.
type ReminderKey = (i64, u64);

/// Starts the background calendar-reminder poller. Unlike `meeting_detector::start`, this
/// has no window-enumeration dependency - but it's still desktop-only in practice, since
/// `show_meeting_notification` no-ops on iOS (see the module doc comment).
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        poll_loop(app).await;
    });
    info!("✅ Calendar reminder poller started");
}

async fn poll_loop<R: Runtime>(app: AppHandle<R>) {
    let mut already_notified: HashSet<ReminderKey> = HashSet::new();

    loop {
        tokio::time::sleep(POLL_INTERVAL).await;

        let Some(state) = app.try_state::<AppState>() else {
            // Not managed yet (before onboarding completes) - retry next cycle.
            continue;
        };

        let reminder_minutes = match load_reminder_minutes(&app).await {
            Some(minutes) if !minutes.is_empty() => minutes,
            Some(_) => continue, // reminders disabled
            None => {
                warn!(
                    "Calendar reminder poller: failed to load notification settings, skipping cycle"
                );
                continue;
            }
        };

        let now = Utc::now();
        already_notified.retain(|(start_ts, _)| {
            now.timestamp() - start_ts < DEDUP_RETENTION.num_seconds()
        });

        let mut events = fetch_google_events(state.clone()).await;
        events.extend(fetch_microsoft_events(state.clone()).await);

        for event in events {
            let Some(platform) = infer_platform(&event.meeting_link) else {
                continue;
            };

            for &minutes_before in &reminder_minutes {
                let fire_at = event.start - ChronoDuration::minutes(minutes_before as i64);
                // Fires once per (event, bucket) in the poll cycle whose window it falls
                // into - a POLL_INTERVAL-wide tolerance so normal scheduling jitter can't
                // cause a reminder to be silently skipped, without ever double-firing it.
                if fire_at > now || fire_at <= now - POLL_INTERVAL {
                    continue;
                }

                let key = (event.start.timestamp(), minutes_before);
                if !already_notified.insert(key) {
                    continue;
                }

                let detected = DetectedMeeting {
                    platform,
                    meeting_name: event.summary.clone(),
                };
                let app_for_notification = app.clone();
                // A throwaway tracked-recording handle, deliberately distinct from
                // `meeting_detector`'s own: sharing that one would let its window-close
                // watchdog auto-stop a calendar-triggered recording within ~15s of it
                // starting, since no matching meeting-app window may ever appear (see
                // `meeting_detector::detector::monitor_loop`'s stop-check).
                let tracked_recording = Arc::new(Mutex::new(None));
                tokio::spawn(async move {
                    if let Err(e) = show_meeting_notification(
                        app_for_notification,
                        detected,
                        tracked_recording,
                    )
                    .await
                    {
                        warn!("Calendar reminder poller: failed to show notification: {}", e);
                    }
                });
            }
        }
    }
}

/// `None` on a settings-load failure (caller should skip this cycle and retry); `Some(vec![])`
/// when reminders are disabled; otherwise the configured lead times plus an implicit `0`
/// ("meeting is starting now") bucket.
async fn load_reminder_minutes<R: Runtime>(app: &AppHandle<R>) -> Option<Vec<u64>> {
    let consent_manager = ConsentManager::new(app.clone()).ok()?;
    let settings = consent_manager.load_settings().await.ok()?;

    if !settings.notification_preferences.show_meeting_reminders {
        return Some(Vec::new());
    }

    let mut minutes = settings.notification_preferences.meeting_reminder_minutes.clone();
    if !minutes.contains(&0) {
        minutes.push(0);
    }
    Some(minutes)
}

async fn fetch_google_events(state: tauri::State<'_, AppState>) -> Vec<PendingEvent> {
    match google_calendar::api_get_upcoming_calendar_events(state, Some(FETCH_LIMIT)).await {
        Ok(events) => events
            .into_iter()
            .filter_map(|event| {
                event.meeting_link.map(|meeting_link| PendingEvent {
                    summary: event.summary,
                    start: event.start,
                    meeting_link,
                })
            })
            .collect(),
        Err(e) => {
            warn!(
                "Calendar reminder poller: failed to fetch Google calendar events: {}",
                e
            );
            Vec::new()
        }
    }
}

async fn fetch_microsoft_events(state: tauri::State<'_, AppState>) -> Vec<PendingEvent> {
    match microsoft_calendar::api_get_upcoming_microsoft_calendar_events(state, Some(FETCH_LIMIT))
        .await
    {
        Ok(events) => events
            .into_iter()
            .filter_map(|event| {
                event.meeting_link.map(|meeting_link| PendingEvent {
                    summary: event.summary,
                    start: event.start,
                    meeting_link,
                })
            })
            .collect(),
        Err(e) => {
            warn!(
                "Calendar reminder poller: failed to fetch Microsoft calendar events: {}",
                e
            );
            Vec::new()
        }
    }
}

fn infer_platform(meeting_link: &str) -> Option<MeetingPlatform> {
    if meeting_link.contains("zoom.us") {
        Some(MeetingPlatform::Zoom)
    } else if meeting_link.contains("meet.google.com") {
        Some(MeetingPlatform::GoogleMeet)
    } else if meeting_link.contains("teams.microsoft.com") || meeting_link.contains("teams.live.com")
    {
        Some(MeetingPlatform::MicrosoftTeams)
    } else {
        None
    }
}
