use chrono::{DateTime, Utc};
use serde::Deserialize;

pub struct CalendarEvent {
    /// Google's event id (stable for the event, unique within its calendar).
    pub id: String,
    pub summary: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub attendees: Vec<CalendarEventAttendee>,
    /// Link to the event's page in Google Calendar ("view" link).
    pub html_link: Option<String>,
    /// Link to join the video call ("join" link), preferring a
    /// `conferenceData` video entry point (covers Meet/Zoom/etc. added via
    /// the conferencing picker) and falling back to the legacy `hangoutLink`.
    pub meeting_link: Option<String>,
    /// Free-text location ("Room 2"), if the event has one.
    pub location: Option<String>,
}

pub struct CalendarEventAttendee {
    pub email: String,
    pub display_name: Option<String>,
    pub is_self: bool,
}

#[derive(Deserialize)]
struct EventsListResponse {
    #[serde(default)]
    items: Vec<RawEvent>,
}

#[derive(Deserialize)]
struct RawEvent {
    #[serde(default)]
    id: String,
    #[serde(default)]
    summary: String,
    start: RawEventTime,
    end: RawEventTime,
    #[serde(default)]
    attendees: Vec<RawAttendee>,
    #[serde(rename = "htmlLink")]
    html_link: Option<String>,
    #[serde(rename = "hangoutLink")]
    hangout_link: Option<String>,
    #[serde(rename = "conferenceData")]
    conference_data: Option<RawConferenceData>,
    #[serde(default)]
    location: Option<String>,
}

#[derive(Deserialize)]
struct RawConferenceData {
    #[serde(default, rename = "entryPoints")]
    entry_points: Vec<RawEntryPoint>,
}

#[derive(Deserialize)]
struct RawEntryPoint {
    #[serde(rename = "entryPointType")]
    entry_point_type: String,
    uri: Option<String>,
}

#[derive(Deserialize)]
struct RawEventTime {
    // Absent for all-day events, which only carry a `date` field -- those
    // are skipped below since they have no meaningful time window to
    // overlap-match a recording against.
    #[serde(rename = "dateTime")]
    date_time: Option<String>,
}

#[derive(Deserialize)]
struct RawAttendee {
    email: String,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    #[serde(default, rename = "self")]
    is_self: bool,
}

/// Fetches events on the connected user's primary calendar overlapping
/// `[time_min, time_max]`.
pub async fn list_events_in_window(
    access_token: &str,
    time_min: DateTime<Utc>,
    time_max: DateTime<Utc>,
) -> Result<Vec<CalendarEvent>, String> {
    let client = reqwest::Client::new();

    let response = client
        .get("https://www.googleapis.com/calendar/v3/calendars/primary/events")
        .bearer_auth(access_token)
        .query(&[
            ("timeMin", time_min.to_rfc3339()),
            ("timeMax", time_max.to_rfc3339()),
            ("singleEvents", "true".to_string()),
            ("orderBy", "startTime".to_string()),
        ])
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Google Calendar: {}", e))?;

    if !response.status().is_success() {
        return Err(format!(
            "Google Calendar API returned status {}",
            response.status()
        ));
    }

    let parsed: EventsListResponse = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse Google Calendar response: {}", e))?;

    let events = parsed
        .items
        .into_iter()
        .filter_map(|raw| {
            let start = raw.start.date_time.as_deref()?;
            let end = raw.end.date_time.as_deref()?;
            let start = DateTime::parse_from_rfc3339(start)
                .ok()?
                .with_timezone(&Utc);
            let end = DateTime::parse_from_rfc3339(end).ok()?.with_timezone(&Utc);
            let meeting_link = raw
                .conference_data
                .and_then(|cd| {
                    cd.entry_points
                        .into_iter()
                        .find(|ep| ep.entry_point_type == "video")
                })
                .and_then(|ep| ep.uri)
                .or(raw.hangout_link);
            Some(CalendarEvent {
                id: raw.id,
                summary: raw.summary,
                start,
                end,
                attendees: raw
                    .attendees
                    .into_iter()
                    .map(|a| CalendarEventAttendee {
                        email: a.email,
                        display_name: a.display_name,
                        is_self: a.is_self,
                    })
                    .collect(),
                html_link: raw.html_link,
                meeting_link,
                location: raw.location.filter(|l| !l.trim().is_empty()),
            })
        })
        .collect();

    Ok(events)
}

/// Picks the calendar event that best matches a recording's `[started_at,
/// ended_at]` window: the event with the greatest time overlap, or if no
/// event overlaps at all, the one whose start time is nearest -- the same
/// matching idiom used elsewhere to align transcript rows with diarization
/// segments.
pub fn best_matching_event<'a>(
    events: &'a [CalendarEvent],
    started_at: DateTime<Utc>,
    ended_at: DateTime<Utc>,
) -> Option<&'a CalendarEvent> {
    let overlap_seconds = |event: &CalendarEvent| -> i64 {
        let overlap_start = event.start.max(started_at);
        let overlap_end = event.end.min(ended_at);
        (overlap_end - overlap_start).num_seconds().max(0)
    };

    events
        .iter()
        .max_by_key(|event| overlap_seconds(event))
        .filter(|event| overlap_seconds(event) > 0)
        .or_else(|| {
            events
                .iter()
                .min_by_key(|event| (event.start - started_at).num_seconds().abs())
        })
}
