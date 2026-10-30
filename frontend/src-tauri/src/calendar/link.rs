//! Suggesting, and storing, the calendar event a finished recording belongs to.
//!
//! A take started with the plain Record button has no event. Its time still says which meeting it
//! was, so the Outcome tab asks the connected calendars (Apple, Google, Microsoft) for the event that
//! overlaps the recording and offers the link; the person links it or dismisses it.

use crate::calendar::client::list_events_in_window as google_events;
use crate::calendar::microsoft_client::list_events_in_window as microsoft_events;
use crate::database::repositories::calendar::CalendarRepository;
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::microsoft_calendar::MicrosoftCalendarRepository;
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use skjald_core::calendar::types::{CalendarEvent, EventAttendee};
use skjald_core::database::repositories::recording_extras::CalendarEventLink;
use tauri::{AppHandle, Runtime, State};

/// Events starting this long before, or ending this long after, the recording are looked at too.
const PADDING_MINUTES: i64 = 10;
/// The event must cover at least this share of the recording (or the recording of the event).
const MIN_OVERLAP_SHARE: f64 = 0.4;

/// An event the recording most likely belongs to.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarLinkSuggestion {
    pub id: String,
    pub source: String,
    pub title: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    /// The other attendees' names (the person themself is not in it).
    pub attendees: Vec<String>,
}

/// The event with the greatest overlap with `[from, to]`, if it covers enough of either side.
/// Unlike `best_matching_event` there is no "nearest start" fallback: a suggestion that does not
/// overlap would be a guess.
fn overlapping(events: &[CalendarEvent], from: DateTime<Utc>, to: DateTime<Utc>) -> Option<&CalendarEvent> {
    let overlap = |e: &CalendarEvent| (e.end.min(to) - e.start.max(from)).num_seconds().max(0) as f64;
    let recorded = (to - from).num_seconds().max(1) as f64;
    events
        .iter()
        // An all-day entry says nothing about which meeting this was.
        .filter(|e| (e.end - e.start) < Duration::hours(20))
        .filter(|e| {
            let o = overlap(e);
            let held = (e.end - e.start).num_seconds().max(1) as f64;
            o > 0.0 && (o / recorded >= MIN_OVERLAP_SHARE || o / held >= MIN_OVERLAP_SHARE)
        })
        .max_by(|a, b| overlap(a).total_cmp(&overlap(b)))
}

fn suggestion(event: &CalendarEvent, source: &str) -> CalendarLinkSuggestion {
    let attendees = event
        .attendees
        .iter()
        .filter(|a| !a.is_self)
        .map(|a| {
            a.display_name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| a.email.split('@').next().unwrap_or(&a.email).to_string())
        })
        .collect();
    CalendarLinkSuggestion {
        id: event.id.clone(),
        source: source.into(),
        title: event.summary.clone(),
        start: event.start,
        end: event.end,
        attendees,
    }
}

/// The calendar event that fits this recording's time, or `None`: already linked, not connected,
/// no overlapping event, or any failure (a suggestion is a convenience, never an error).
#[tauri::command]
pub async fn api_suggest_calendar_link<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<Option<CalendarLinkSuggestion>, String> {
    let pool = state.db_manager.pool();
    if CalendarEventLink::load(pool, &meeting_id).await.map_err(|e| e.to_string())?.is_some() {
        return Ok(None);
    }
    let Some(meeting) = MeetingsRepository::get_meeting_metadata(pool, &meeting_id)
        .await
        .map_err(|e| format!("Failed to load meeting: {e}"))?
    else {
        return Ok(None);
    };
    let (Some(started), Some(ended)) = (meeting.started_at, meeting.ended_at) else { return Ok(None) };
    let (Ok(started), Ok(ended)) = (DateTime::parse_from_rfc3339(&started), DateTime::parse_from_rfc3339(&ended)) else {
        return Ok(None);
    };
    let (started, ended) = (started.with_timezone(&Utc), ended.with_timezone(&Utc));
    let pad = Duration::minutes(PADDING_MINUTES);

    // The device's own calendars first, as everywhere: they often mirror Google and Outlook.
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    if let Ok(apple) = crate::eventkit::between(&app, (started - pad).timestamp_millis(), (ended + pad).timestamp_millis(), 50).await {
        let events: Vec<CalendarEvent> = apple
            .into_iter()
            .filter(|e| !e.id.is_empty())
            .filter_map(|e| {
                Some(CalendarEvent {
                    id: e.id,
                    summary: e.summary,
                    start: DateTime::parse_from_rfc3339(&e.start).ok()?.with_timezone(&Utc),
                    end: DateTime::parse_from_rfc3339(&e.end).ok()?.with_timezone(&Utc),
                    attendees: e
                        .attendees
                        .into_iter()
                        .map(|name| EventAttendee { email: String::new(), display_name: Some(name), is_self: false })
                        .collect(),
                    html_link: None,
                    meeting_link: e.meeting_link,
                    location: e.location,
                })
            })
            .collect();
        if let Some(event) = overlapping(&events, started, ended) {
            return Ok(Some(suggestion(event, "apple")));
        }
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    let _ = &app;

    if let Ok(Some(connection)) = CalendarRepository::get_connection(pool).await {
        if let Ok(token) = crate::calendar::commands::get_valid_access_token(pool, connection).await {
            if let Ok(events) = google_events(&token, started - pad, ended + pad).await {
                if let Some(event) = overlapping(&events, started, ended) {
                    return Ok(Some(suggestion(event, "google")));
                }
            }
        }
    }
    if let Ok(Some(connection)) = MicrosoftCalendarRepository::get_connection(pool).await {
        let account = connection.microsoft_account_email.clone();
        if let Ok(token) = crate::calendar::microsoft_commands::get_valid_access_token(pool, connection).await {
            if let Ok(events) = microsoft_events(&token, &account, started - pad, ended + pad).await {
                if let Some(event) = overlapping(&events, started, ended) {
                    return Ok(Some(suggestion(event, "microsoft")));
                }
            }
        }
    }
    Ok(None)
}

/// Links a saved session to a calendar event (what the Outcome tab's "Link" does).
#[tauri::command]
pub async fn api_link_calendar_event(
    state: State<'_, AppState>,
    meeting_id: String,
    id: String,
    source: String,
    attendees: Vec<String>,
) -> Result<(), String> {
    let link = CalendarEventLink::parse(&id, &source)
        .ok_or_else(|| "That is not a calendar event I can link".to_string())?
        .with_attendees(&attendees);
    link.store(state.db_manager.pool(), &meeting_id).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 28, h, m, 0).unwrap()
    }
    fn event(id: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> CalendarEvent {
        CalendarEvent {
            id: id.into(),
            summary: id.into(),
            start: from,
            end: to,
            attendees: vec![],
            html_link: None,
            meeting_link: None,
            location: None,
        }
    }

    #[test]
    fn a_meeting_that_began_a_minute_before_the_recording_fits() {
        let events = [event("jonas", at(13, 0), at(13, 45))];
        assert_eq!(overlapping(&events, at(13, 1), at(13, 46)).map(|e| e.id.as_str()), Some("jonas"));
    }

    #[test]
    fn no_overlap_is_no_suggestion_even_when_the_start_is_near() {
        let events = [event("earlier", at(12, 0), at(13, 0))];
        assert!(overlapping(&events, at(13, 5), at(13, 50)).is_none());
    }

    #[test]
    fn a_brief_brush_with_a_long_meeting_is_not_it() {
        let events = [event("workshop", at(9, 0), at(17, 0))];
        assert!(overlapping(&events, at(16, 55), at(17, 10)).is_none());
    }

    #[test]
    fn all_day_entries_are_skipped_and_the_larger_overlap_wins() {
        let events = [
            event("holiday", at(0, 0), at(0, 0) + Duration::hours(24)),
            event("a", at(13, 0), at(13, 20)),
            event("b", at(13, 20), at(14, 0)),
        ];
        assert_eq!(overlapping(&events, at(13, 15), at(14, 0)).map(|e| e.id.as_str()), Some("b"));
    }
}
