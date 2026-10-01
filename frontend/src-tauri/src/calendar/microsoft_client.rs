use chrono::{DateTime, NaiveDateTime, Utc};
use serde::Deserialize;

pub struct CalendarEvent {
    /// Graph's event id.
    pub id: String,
    pub summary: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub attendees: Vec<CalendarEventAttendee>,
    /// Link to the event's page in Outlook ("view" link), from Graph's `webLink`.
    pub html_link: Option<String>,
    /// Link to join the video call (Teams), from `onlineMeeting.joinUrl`.
    pub meeting_link: Option<String>,
    /// Free-text location ("Room 2"), from `location.displayName`.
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
    value: Vec<RawEvent>,
}

#[derive(Deserialize)]
struct RawEvent {
    #[serde(default)]
    id: String,
    #[serde(default)]
    subject: String,
    start: RawEventTime,
    end: RawEventTime,
    #[serde(default)]
    attendees: Vec<RawAttendee>,
    #[serde(rename = "webLink")]
    web_link: Option<String>,
    #[serde(rename = "onlineMeeting")]
    online_meeting: Option<RawOnlineMeeting>,
    #[serde(default, rename = "isAllDay")]
    is_all_day: bool,
    #[serde(default)]
    location: Option<RawLocation>,
}

#[derive(Deserialize)]
struct RawLocation {
    #[serde(default, rename = "displayName")]
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct RawOnlineMeeting {
    #[serde(rename = "joinUrl")]
    join_url: Option<String>,
}

#[derive(Deserialize)]
struct RawEventTime {
    // With the `Prefer: outlook.timezone="UTC"` header, Graph returns a naive
    // datetime string with no offset (e.g. "2023-03-22T02:30:00.0000000"),
    // unlike Google's RFC3339 -- see `parse_graph_datetime`.
    #[serde(rename = "dateTime")]
    date_time: String,
}

#[derive(Deserialize)]
struct RawAttendee {
    #[serde(rename = "emailAddress")]
    email_address: RawEmailAddress,
}

#[derive(Deserialize)]
struct RawEmailAddress {
    #[serde(default)]
    name: Option<String>,
    address: String,
}

fn parse_graph_datetime(value: &str) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f")
        .ok()
        .map(|naive| naive.and_utc())
}

/// Lists events on the connected account's default calendar overlapping
/// `[time_min, time_max]`, via Graph's `calendarView` endpoint (which -- unlike
/// `/events` -- correctly expands recurring events across the window, Google's
/// `singleEvents=true&orderBy=startTime` equivalent). `account_email` is used
/// to derive `is_self` on each attendee, since Graph attendee objects carry no
/// boolean like Google's `self: true`.
pub async fn list_events_in_window(
    access_token: &str,
    account_email: &str,
    time_min: DateTime<Utc>,
    time_max: DateTime<Utc>,
) -> Result<Vec<CalendarEvent>, String> {
    let client = reqwest::Client::new();
    let response = client
        .get("https://graph.microsoft.com/v1.0/me/calendarView")
        .bearer_auth(access_token)
        .header("Prefer", "outlook.timezone=\"UTC\"")
        .query(&[
            ("startDateTime", time_min.to_rfc3339()),
            ("endDateTime", time_max.to_rfc3339()),
        ])
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Microsoft Calendar: {}", e))?;

    if !response.status().is_success() {
        return Err(format!(
            "Microsoft Graph calendarView returned status {}",
            response.status()
        ));
    }

    let parsed: EventsListResponse = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse Microsoft Calendar response: {}", e))?;

    let account_email_lower = account_email.to_lowercase();

    let events = parsed
        .value
        .into_iter()
        .filter(|raw| !raw.is_all_day)
        .filter_map(|raw| {
            let start = parse_graph_datetime(&raw.start.date_time)?;
            let end = parse_graph_datetime(&raw.end.date_time)?;
            let meeting_link = raw.online_meeting.and_then(|m| m.join_url);
            Some(CalendarEvent {
                id: raw.id,
                summary: raw.subject,
                start,
                end,
                attendees: raw
                    .attendees
                    .into_iter()
                    .map(|a| {
                        let is_self =
                            a.email_address.address.to_lowercase() == account_email_lower;
                        CalendarEventAttendee {
                            email: a.email_address.address,
                            display_name: a.email_address.name,
                            is_self,
                        }
                    })
                    .collect(),
                html_link: raw.web_link,
                meeting_link,
                location: raw
                    .location
                    .and_then(|l| l.display_name)
                    .filter(|l| !l.trim().is_empty()),
            })
        })
        .collect();

    Ok(events)
}

/// Picks the calendar event that best matches a recording's `[started_at,
/// ended_at]` window: the event with the greatest time overlap, or if no
/// event overlaps at all, the one whose start time is nearest -- same
/// matching idiom used elsewhere to align transcript rows with diarization
/// segments.
pub fn best_matching_event<'a>(
    events: &'a [CalendarEvent],
    started_at: DateTime<Utc>,
    ended_at: DateTime<Utc>,
) -> Option<&'a CalendarEvent> {
    let overlap_seconds = |event: &CalendarEvent| {
        let overlap_start = event.start.max(started_at);
        let overlap_end = event.end.min(ended_at);
        (overlap_end - overlap_start).num_seconds().max(0)
    };

    let best_overlap = events
        .iter()
        .filter(|event| overlap_seconds(event) > 0)
        .max_by_key(|event| overlap_seconds(event));

    best_overlap.or_else(|| {
        events
            .iter()
            .min_by_key(|event| (event.start - started_at).num_seconds().abs())
    })
}
