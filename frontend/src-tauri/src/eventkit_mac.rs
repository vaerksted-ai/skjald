//! Apple Calendar through EventKit on the Mac: the same read-only reading the iOS plugin
//! (`plugins/tauri-plugin-eventkit`) does, written against the objc2 bindings because macOS is
//! not a Tauri mobile target and has no Swift plugin. See `eventkit.rs` for the commands.
//!
//! An `EKEventStore` is not `Send`, so every call makes its own and drops it; callers run these
//! functions on a blocking thread.

use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2::sel;
use objc2_event_kit::{EKCalendar, EKEntityType, EKEvent, EKEventAvailability, EKEventStatus, EKEventStore, EKParticipant, EKParticipantStatus};
use objc2_foundation::{NSArray, NSDate, NSError, NSObjectProtocol};

use std::collections::HashMap;

/// How long to wait for the person to answer the system prompt.
const PROMPT_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// One timed event, in the shape `eventkit.rs` turns into the other calendar sources' JSON.
pub struct MacEvent {
    /// `EKEvent.eventIdentifier` (shared by every occurrence of a recurring event). Empty if EventKit gave none.
    pub id: String,
    pub summary: String,
    pub start: String,
    pub end: String,
    pub location: Option<String>,
    pub meeting_link: Option<String>,
    pub attendees: Vec<String>,
}

/// One calendar, in the shape `eventkit.rs` turns into the command's JSON.
pub struct MacCalendar {
    pub id: String,
    pub title: String,
    pub source_title: String,
    pub kind: &'static str,
    pub allows_writes: bool,
}

// ---------------------------------------------------------------- pure mapping

/// `EKCalendarType` as the frontend names it, identical to the iOS plugin.
pub(crate) fn kind_name(raw: isize) -> &'static str {
    match raw {
        1 => "caldav",
        2 => "exchange",
        3 => "subscription",
        4 => "birthday",
        _ => "local",
    }
}

/// The authorization status as the frontend names it, identical to the iOS plugin:
/// `not_determined` | `authorized` | `write_only` | `denied` | `restricted`. Before macOS 14 the
/// full-access value (3) was `Authorized`, so one table serves both.
pub(crate) fn state_name(raw: isize) -> &'static str {
    match raw {
        0 => "not_determined",
        1 => "restricted",
        2 => "denied",
        3 => "authorized",
        4 => "write_only",
        _ => "denied",
    }
}

/// The first Zoom, Meet, Teams or Webex URL in the event's url, location or notes, in that order.
pub(crate) fn find_meeting_link(fields: &[Option<&str>]) -> Option<String> {
    use std::sync::OnceLock;
    static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    let re = PATTERN.get_or_init(|| {
        regex::Regex::new(
            r#"(?i)https?://[^\s<>"']*(zoom\.us|meet\.google\.com|teams\.microsoft\.com|teams\.live\.com|webex\.com)[^\s<>"']*"#,
        )
        .expect("meeting link pattern")
    });
    fields.iter().flatten().find_map(|text| re.find(text).map(|m| m.as_str().to_string()))
}

/// An attendee's display name, else the local part of their mailto address.
pub(crate) fn attendee_name(name: Option<&str>, url: &str) -> Option<String> {
    if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
        return Some(name.to_string());
    }
    let address = url.strip_prefix("mailto:").unwrap_or(url);
    address.split('@').next().filter(|local| !local.is_empty()).map(str::to_string)
}

fn non_empty(text: Option<String>) -> Option<String> {
    text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

fn iso(seconds: f64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis((seconds * 1000.0) as i64)
        .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

// ---------------------------------------------------------------- EventKit

pub fn status() -> &'static str {
    let raw = unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) };
    state_name(raw.0)
}

/// Shows the system prompt (macOS 14+: full access; older: the single calendar permission) and
/// answers with the resulting state.
pub fn request_access() -> Result<&'static str, String> {
    let store = unsafe { EKEventStore::new() };
    let (tx, rx) = mpsc::channel::<()>();
    let handler = RcBlock::new(move |_granted: Bool, _error: *mut NSError| {
        let _ = tx.send(());
    });
    unsafe {
        if store.respondsToSelector(sel!(requestFullAccessToEventsWithCompletion:)) {
            store.requestFullAccessToEventsWithCompletion(&*handler as *const _ as *mut _);
        } else {
            #[allow(deprecated)]
            store.requestAccessToEntityType_completion(EKEntityType::Event, &*handler as *const _ as *mut _);
        }
    }
    rx.recv_timeout(PROMPT_TIMEOUT).map_err(|_| "No answer to the calendar permission prompt".to_string())?;
    Ok(status())
}

pub fn calendars() -> Vec<MacCalendar> {
    if status() != "authorized" {
        return Vec::new();
    }
    let store = unsafe { EKEventStore::new() };
    let found = unsafe { store.calendarsForEntityType(EKEntityType::Event) };
    found.iter().map(|c| unsafe { describe_calendar(&c) }).collect()
}

unsafe fn describe_calendar(calendar: &EKCalendar) -> MacCalendar {
    MacCalendar {
        id: calendar.calendarIdentifier().to_string(),
        title: calendar.title().to_string(),
        source_title: calendar.source().map(|s| s.title().to_string()).unwrap_or_default(),
        kind: kind_name(calendar.r#type().0),
        allows_writes: calendar.allowsContentModifications(),
    }
}

/// Timed, not cancelled, not declined and not free events from the calendars that count
/// (`overrides`: the person's explicit choices, see `eventkit::calendar_included`) starting in
/// `[from_ms, to_ms]`, soonest first.
pub fn events(from_ms: i64, to_ms: i64, limit: usize, overrides: &HashMap<String, bool>) -> Vec<MacEvent> {
    let state = status();
    if state != "authorized" {
        log::info!("eventkit(mac): not reading events, access is '{}'", state);
        return Vec::new();
    }
    let store = unsafe { EKEventStore::new() };
    let start = NSDate::dateWithTimeIntervalSince1970(from_ms as f64 / 1000.0);
    let end = NSDate::dateWithTimeIntervalSince1970(to_ms as f64 / 1000.0);
    let chosen: Vec<Retained<EKCalendar>> = unsafe { store.calendarsForEntityType(EKEntityType::Event) }
        .iter()
        .filter(|c| unsafe {
            crate::eventkit::calendar_included(kind_name(c.r#type().0), overrides.get(&c.calendarIdentifier().to_string()).copied())
        })
        .collect();
    // `None` would mean every calendar, so "none selected" must not reach the predicate.
    if chosen.is_empty() {
        log::info!("eventkit(mac): no calendars count (all excluded or none on this Mac)");
        return Vec::new();
    }
    log::info!("eventkit(mac): reading {} calendar(s)", chosen.len());
    let chosen = NSArray::from_retained_slice(&chosen);
    let found = unsafe {
        let predicate = store.predicateForEventsWithStartDate_endDate_calendars(&start, &end, Some(&chosen));
        store.eventsMatchingPredicate(&predicate)
    };
    log::info!("eventkit(mac): {} event(s) in the window before filtering", found.len());
    let mut keyed: Vec<(f64, MacEvent)> = found
        .iter()
        .filter(|event| unsafe {
            !event.isAllDay()
                && event.status() != EKEventStatus::Canceled
                && event.availability() != EKEventAvailability::Free
                && !declined(event)
        })
        .map(|event| unsafe { (event.startDate().timeIntervalSince1970(), describe(&event)) })
        .collect();
    keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    keyed.into_iter().take(limit).map(|(_, e)| e).collect()
}

unsafe fn declined(event: &EKEvent) -> bool {
    event
        .attendees()
        .map(|people| people.iter().any(|p| p.isCurrentUser() && p.participantStatus() == EKParticipantStatus::Declined))
        .unwrap_or(false)
}

unsafe fn describe(event: &EKEvent) -> MacEvent {
    let attendees = event
        .attendees()
        .map(|people| {
            people
                .iter()
                .filter(|p: &Retained<EKParticipant>| !p.isCurrentUser())
                .filter_map(|p| {
                    let name = p.name().map(|n| n.to_string());
                    let url = p.URL().absoluteString().map(|u| u.to_string()).unwrap_or_default();
                    attendee_name(name.as_deref(), &url)
                })
                .collect()
        })
        .unwrap_or_default();
    let location = non_empty(event.location().map(|l| l.to_string()));
    let url = event.URL().and_then(|u| u.absoluteString()).map(|u| u.to_string());
    let notes = event.notes().map(|n| n.to_string());
    MacEvent {
        id: event.eventIdentifier().map(|i| i.to_string()).unwrap_or_default(),
        summary: event.title().to_string(),
        start: iso(event.startDate().timeIntervalSince1970()),
        end: iso(event.endDate().timeIntervalSince1970()),
        meeting_link: find_meeting_link(&[url.as_deref(), location.as_deref(), notes.as_deref()]),
        location,
        attendees,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_match_the_ios_plugin() {
        assert_eq!(state_name(0), "not_determined");
        assert_eq!(state_name(1), "restricted");
        assert_eq!(state_name(2), "denied");
        assert_eq!(state_name(3), "authorized");
        assert_eq!(state_name(4), "write_only");
        assert_eq!(state_name(99), "denied");
    }

    #[test]
    fn finds_the_first_meeting_link_in_field_order() {
        let found = find_meeting_link(&[None, Some("Room 4"), Some("Join https://acme.zoom.us/j/123?pwd=x now")]);
        assert_eq!(found.as_deref(), Some("https://acme.zoom.us/j/123?pwd=x"));
        let url_first = find_meeting_link(&[Some("https://meet.google.com/abc-defg-hij"), Some("https://zoom.us/j/1")]);
        assert_eq!(url_first.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        assert!(find_meeting_link(&[Some("https://example.com/agenda"), None]).is_none());
        assert!(find_meeting_link(&[]).is_none());
    }

    #[test]
    fn attendee_falls_back_to_the_mail_local_part() {
        assert_eq!(attendee_name(Some(" Ada Lovelace "), "mailto:ada@x.org").as_deref(), Some("Ada Lovelace"));
        assert_eq!(attendee_name(None, "mailto:ada@x.org").as_deref(), Some("ada"));
        assert_eq!(attendee_name(Some(""), "mailto:bob@x.org").as_deref(), Some("bob"));
        assert_eq!(attendee_name(None, "mailto:"), None);
    }

    #[test]
    fn kinds_match_the_ios_plugin() {
        assert_eq!(kind_name(0), "local");
        assert_eq!(kind_name(1), "caldav");
        assert_eq!(kind_name(2), "exchange");
        assert_eq!(kind_name(3), "subscription");
        assert_eq!(kind_name(4), "birthday");
        assert_eq!(kind_name(99), "local");
    }

    #[test]
    fn iso_is_utc_seconds() {
        assert_eq!(iso(0.0), "1970-01-01T00:00:00Z");
    }
}
