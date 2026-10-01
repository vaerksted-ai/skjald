use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use log::{info, warn};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::Mutex;

use crate::calendar::commands as google_calendar;
use crate::calendar::microsoft_commands as microsoft_calendar;
#[cfg(not(target_os = "macos"))]
use crate::meeting_detector::notification::show_meeting_notification;
#[cfg(not(target_os = "macos"))]
use crate::meeting_detector::types::DetectedMeeting;
use crate::meeting_detector::types::MeetingPlatform;
use crate::notifications::settings::{reminder_lead_minutes, ConsentManager};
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
/// structurally-identical but distinct types, one per provider module. `meeting_link` is
/// `None` for an in-person event; only the Mac banner reminds for those ("record the room").
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct PendingEvent {
    /// The provider's event id and which provider ('apple' | 'google' | 'microsoft'): what the
    /// recording started from the banner is linked to.
    id: String,
    source: &'static str,
    summary: String,
    start: DateTime<Utc>,
    meeting_link: Option<String>,
    /// The other attendees' names (the person themself excluded), kept on the session for naming speakers.
    attendees: Vec<String>,
}

/// What Settings > Notifications asks of this poller.
struct ReminderConfig {
    /// Minutes before the start; Settings stores exactly one (5, 10 or 15).
    lead_minutes: u64,
    /// Keep reminding while the main window is closed (hidden to the menu bar).
    when_window_closed: bool,
}

/// "Standup starts in 5 minutes" (prototype `notifs`).
pub(crate) fn reminder_title(summary: &str, minutes: u64) -> String {
    format!("{} starts in {} minute{}", summary, minutes, if minutes == 1 { "" } else { "s" })
}

/// Banner body: the platform for a linked event, the prototype's line for one with no link.
pub(crate) fn reminder_body(platform: Option<MeetingPlatform>) -> String {
    match platform {
        Some(p) => format!("{} call. Record from here.", p.label()),
        None => "No link on the invite, so record the room from here.".to_string(),
    }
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

        let config = match load_reminder_config(&app).await {
            Some(Some(config)) => config,
            Some(None) => continue, // reminders disabled
            None => {
                warn!(
                    "Calendar reminder poller: failed to load notification settings, skipping cycle"
                );
                continue;
            }
        };

        if !config.when_window_closed && !main_window_showing(&app) {
            continue;
        }

        let now = Utc::now();
        already_notified.retain(|(start_ts, _)| {
            now.timestamp() - start_ts < DEDUP_RETENTION.num_seconds()
        });

        let mut events = fetch_google_events(state.clone()).await;
        events.extend(fetch_microsoft_events(state.clone()).await);
        #[cfg(target_os = "macos")]
        events.extend(fetch_apple_events(&app).await);

        for event in events {
            let platform = event.meeting_link.as_deref().and_then(infer_platform);
            // Only the Mac banner (Record / Not now, window closed) reminds for events
            // without a recognised video link; the other desktops' native notification is
            // built around a detected call platform.
            #[cfg(not(target_os = "macos"))]
            if platform.is_none() {
                continue;
            }

            let minutes_before = config.lead_minutes;
            let fire_at = event.start - ChronoDuration::minutes(minutes_before as i64);
            // Fires once per (event, lead) in the poll cycle whose window it falls into - a
            // POLL_INTERVAL-wide tolerance so normal scheduling jitter can't cause a
            // reminder to be silently skipped, without ever double-firing it.
            if fire_at > now || fire_at <= now - POLL_INTERVAL {
                continue;
            }

            let key = (event.start.timestamp(), minutes_before);
            if !already_notified.insert(key) {
                continue;
            }

            let app_for_notification = app.clone();
            // A throwaway tracked-recording handle, deliberately distinct from
            // `meeting_detector`'s own: sharing that one would let its window-close
            // watchdog auto-stop a calendar-triggered recording within ~15s of it
            // starting, since no matching meeting-app window may ever appear (see
            // `meeting_detector::detector::monitor_loop`'s stop-check).
            let tracked_recording = Arc::new(Mutex::new(None));
            let summary = event.summary.clone();
            #[cfg(target_os = "macos")]
            let calendar_event = crate::database::repositories::recording_extras::CalendarEventLink::parse(&event.id, event.source)
                .map(|link| link.with_attendees(&event.attendees));
            tokio::spawn(async move {
                #[cfg(target_os = "macos")]
                let result = crate::meeting_detector::notification::macos::show_calendar_reminder(
                    app_for_notification,
                    reminder_title(&summary, minutes_before),
                    reminder_body(platform),
                    summary.clone(),
                    platform,
                    calendar_event,
                    tracked_recording,
                )
                .await;
                #[cfg(not(target_os = "macos"))]
                let result = match platform {
                    Some(platform) => {
                        show_meeting_notification(
                            app_for_notification,
                            DetectedMeeting { platform, meeting_name: summary.clone() },
                            tracked_recording,
                        )
                        .await
                    }
                    None => Ok(()),
                };
                if let Err(e) = result {
                    warn!("Calendar reminder poller: failed to show notification: {}", e);
                }
            });
        }
    }
}

/// Whether the main window is on screen. Closing it hides it (the app lives on in the menu
/// bar), so "not visible" is "closed" for Settings > Notifications > On Mac, when the window
/// is closed.
fn main_window_showing<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.get_webview_window("main")
        .map(|w| w.is_visible().unwrap_or(true))
        .unwrap_or(false)
}

/// `None` on a settings-load failure (caller should skip this cycle and retry);
/// `Some(None)` when meeting reminders are off; otherwise the chosen lead time.
async fn load_reminder_config<R: Runtime>(app: &AppHandle<R>) -> Option<Option<ReminderConfig>> {
    let consent_manager = ConsentManager::new(app.clone()).ok()?;
    let settings = consent_manager.load_settings().await.ok()?;
    let prefs = &settings.notification_preferences;
    Some(reminder_lead_minutes(prefs).map(|lead_minutes| ReminderConfig {
        lead_minutes,
        when_window_closed: prefs.show_reminders_when_window_closed,
    }))
}

async fn fetch_google_events(state: tauri::State<'_, AppState>) -> Vec<PendingEvent> {
    match google_calendar::api_get_upcoming_calendar_events(state, Some(FETCH_LIMIT)).await {
        Ok(events) => events
            .into_iter()
            .map(|event| PendingEvent {
                id: event.id,
                source: event.source,
                summary: event.summary,
                start: event.start,
                meeting_link: event.meeting_link,
                attendees: event.attendees,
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
            .map(|event| PendingEvent {
                id: event.id,
                source: event.source,
                summary: event.summary,
                start: event.start,
                meeting_link: event.meeting_link,
                attendees: event.attendees,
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

/// The Mac's own calendars through EventKit (empty unless the person allowed it and has it on).
#[cfg(target_os = "macos")]
async fn fetch_apple_events<R: Runtime>(app: &AppHandle<R>) -> Vec<PendingEvent> {
    match crate::eventkit::upcoming(app, FETCH_LIMIT).await {
        Ok(events) => events
            .into_iter()
            .filter_map(|event| {
                let start = DateTime::parse_from_rfc3339(&event.start).ok()?.with_timezone(&Utc);
                Some(PendingEvent { id: event.id, source: "apple", summary: event.summary, start, meeting_link: event.meeting_link, attendees: event.attendees })
            })
            .collect(),
        Err(e) => {
            warn!("Calendar reminder poller: failed to read Apple calendar events: {}", e);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_and_body_follow_the_prototype() {
        assert_eq!(reminder_title("Standup", 5), "Standup starts in 5 minutes");
        assert_eq!(reminder_title("Standup", 1), "Standup starts in 1 minute");
        assert_eq!(reminder_body(None), "No link on the invite, so record the room from here.");
        assert_eq!(reminder_body(Some(MeetingPlatform::Zoom)), "Zoom call. Record from here.");
    }
}
