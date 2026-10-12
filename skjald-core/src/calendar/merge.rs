//! One entry per meeting. Apple Calendar often shows the same Google or Outlook events that
//! Skjald's own connections return, so without this Home and the reminders would list it twice.
//!
//! A port of `mergeDuplicateEvents` in `frontend/src/services/calendarEvents.ts`. The Swift twin,
//! `Features/Home/EventMerger.swift`, runs it over the three sources (Apple is read in Swift); keep
//! the two in step.

use super::types::UpcomingEvent;
use std::collections::HashMap;

/// The same meeting seen through two sources: same title (case and spacing ignored), starting in
/// the same minute.
pub fn same_meeting_key(event: &UpcomingEvent) -> String {
    let minute = event.start.timestamp_millis().div_euclid(60_000);
    let title = event.summary.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    format!("{title}|{minute}")
}

/// The earliest event in `events` wins a duplicate (callers pass Apple first); what it lacks (a
/// link, a place, attendees) is filled in from the copies. The winner keeps its own id and source;
/// the others' ids are kept beside it in `also_ids`. Order of first appearance is kept.
pub fn merge_duplicate_events(events: Vec<UpcomingEvent>) -> Vec<UpcomingEvent> {
    let mut order: Vec<String> = Vec::new();
    let mut by_meeting: HashMap<String, UpcomingEvent> = HashMap::new();
    for event in events {
        let key = same_meeting_key(&event);
        let Some(kept) = by_meeting.get_mut(&key) else {
            order.push(key.clone());
            by_meeting.insert(key, event);
            continue;
        };
        for other in std::iter::once(&event.id).chain(event.also_ids.iter()) {
            if !other.is_empty() && *other != kept.id && !kept.also_ids.contains(other) {
                kept.also_ids.push(other.clone());
            }
        }
        for source in &event.sources {
            if !kept.sources.contains(source) {
                kept.sources.push(source.clone());
            }
        }
        if kept.calendar_link.is_none() {
            kept.calendar_link = event.calendar_link.clone();
        }
        if kept.meeting_link.is_none() {
            kept.meeting_link = event.meeting_link.clone();
        }
        if kept.location.is_none() {
            kept.location = event.location.clone();
        }
        let mut known: std::collections::HashSet<String> = kept.attendees.iter().map(|n| n.to_lowercase()).collect();
        for name in &event.attendees {
            if known.insert(name.to_lowercase()) {
                kept.attendees.push(name.clone());
            }
        }
    }
    order.into_iter().filter_map(|key| by_meeting.remove(&key)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn ev(id: &str, source: &str, title: &str, minute: u32, second: u32) -> UpcomingEvent {
        let start = Utc.with_ymd_and_hms(2026, 10, 2, 9, minute, second).unwrap();
        UpcomingEvent {
            id: id.into(),
            source: source.into(),
            summary: title.into(),
            start,
            end: start + chrono::Duration::minutes(30),
            calendar_link: None,
            meeting_link: None,
            location: None,
            attendees: vec![],
            sources: vec![source.into()],
            also_ids: vec![],
        }
    }

    #[test]
    fn same_title_in_the_same_minute_is_one_meeting() {
        let mut apple = ev("a1", "apple", "Standup", 0, 0);
        apple.attendees = vec!["Ann".into()];
        let mut google = ev("g1", "google", "  standup ", 0, 40);
        google.meeting_link = Some("https://meet.google.com/x".into());
        google.location = Some("Room 2".into());
        google.attendees = vec!["ann".into(), "Bo".into()];
        let mut ms = ev("m1", "microsoft", "STANDUP", 0, 5);
        ms.calendar_link = Some("https://outlook/m1".into());

        let merged = merge_duplicate_events(vec![apple, google, ms]);
        assert_eq!(merged.len(), 1);
        let m = &merged[0];
        assert_eq!((m.id.as_str(), m.source.as_str()), ("a1", "apple"), "the first source wins");
        assert_eq!(m.also_ids, ["g1", "m1"]);
        assert_eq!(m.sources, ["apple", "google", "microsoft"]);
        assert_eq!(m.meeting_link.as_deref(), Some("https://meet.google.com/x"));
        assert_eq!(m.calendar_link.as_deref(), Some("https://outlook/m1"));
        assert_eq!(m.location.as_deref(), Some("Room 2"));
        assert_eq!(m.attendees, ["Ann", "Bo"], "names are joined without repeating, ignoring case");
    }

    #[test]
    fn a_different_minute_or_title_is_a_different_meeting() {
        let merged = merge_duplicate_events(vec![
            ev("1", "apple", "Standup", 0, 0),
            ev("2", "google", "Standup", 1, 0),
            ev("3", "google", "Retro", 0, 0),
        ]);
        assert_eq!(merged.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["1", "2", "3"]);
    }

    #[test]
    fn a_winner_never_lists_its_own_id_as_also() {
        let mut first = ev("a", "apple", "X", 0, 0);
        first.also_ids = vec!["z".into()];
        let mut second = ev("b", "google", "X", 0, 0);
        second.also_ids = vec!["a".into(), "z".into(), "y".into()];
        let merged = merge_duplicate_events(vec![first, second]);
        assert_eq!(merged[0].also_ids, ["z", "b", "y"]);
    }
}
