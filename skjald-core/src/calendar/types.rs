use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    Google,
    Microsoft,
}

impl Provider {
    /// The `source` an event carries: "google" or "microsoft".
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Google => "google",
            Provider::Microsoft => "microsoft",
        }
    }

    pub fn parse(s: &str) -> Option<Provider> {
        match s {
            "google" => Some(Provider::Google),
            "microsoft" => Some(Provider::Microsoft),
            _ => None,
        }
    }

    /// How the provider is named to the person.
    pub fn label(self) -> &'static str {
        match self {
            Provider::Google => "Google Calendar",
            Provider::Microsoft => "Microsoft Outlook Calendar",
        }
    }
}

/// One event as the provider's API describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct CalendarEvent {
    /// The provider's event id (stable for the event).
    pub id: String,
    pub summary: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub attendees: Vec<EventAttendee>,
    /// The event's page in the provider's calendar ("view" link).
    pub html_link: Option<String>,
    /// The video call ("join" link).
    pub meeting_link: Option<String>,
    pub location: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventAttendee {
    pub email: String,
    pub display_name: Option<String>,
    pub is_self: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionStatus {
    pub email: String,
    pub connected_at: DateTime<Utc>,
}

/// An upcoming event, the shape Home and the reminders use (the web's `UpcomingCalendarEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpcomingEvent {
    pub id: String,
    /// "apple" | "google" | "microsoft": the source that won a duplicate.
    pub source: String,
    pub summary: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub calendar_link: Option<String>,
    pub meeting_link: Option<String>,
    pub location: Option<String>,
    /// The other attendees' names (never the person).
    pub attendees: Vec<String>,
    /// Every source that listed the meeting.
    #[serde(default)]
    pub sources: Vec<String>,
    /// The other sources' ids for the same meeting.
    #[serde(default)]
    pub also_ids: Vec<String>,
}

impl UpcomingEvent {
    pub fn from_event(event: CalendarEvent, provider: Provider) -> Self {
        let attendees = event
            .attendees
            .into_iter()
            .filter(|a| !a.is_self)
            .map(|a| a.display_name.filter(|n| !n.trim().is_empty()).unwrap_or(a.email))
            .collect();
        UpcomingEvent {
            id: event.id,
            source: provider.as_str().to_string(),
            summary: event.summary,
            start: event.start,
            end: event.end,
            calendar_link: event.html_link,
            meeting_link: event.meeting_link,
            location: event.location,
            attendees,
            sources: vec![provider.as_str().to_string()],
            also_ids: Vec::new(),
        }
    }
}
