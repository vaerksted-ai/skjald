// audio/recording_extras.rs
//
// Crash-safe journal for what the recording screen collects beside the audio
// (markers and typed notes). There is no meeting row until the recording is
// stopped and saved, and until then these lived only in the webview. Each one
// is now appended here the moment it is made; `api_save_recording_extras` merges
// the journal with what the webview sends (no duplicates) when the meeting is saved.
//
// The journal is mirrored to `extras-journal.json` in the recording's meeting
// folder so a crash leaves it beside the audio checkpoints. While the take is
// held for consent nothing is written to disk (see `persistence_gate`); the
// journal waits in memory and is flushed on release, or dropped on discard.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::database::repositories::recording_extras::{CalendarEventLink, Marker, RecordingExtras, TypedNote};

pub const JOURNAL_FILE: &str = "extras-journal.json";

/// Two markers closer than this are the same tap.
const SAME_MOMENT: f64 = 0.001;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ExtrasJournal {
    #[serde(default)]
    pub markers: Vec<f64>,
    #[serde(default)]
    pub notes: Vec<TypedNote>,
}

impl ExtrasJournal {
    pub fn is_empty(&self) -> bool {
        self.markers.is_empty() && self.notes.is_empty()
    }

    /// Returns false when this marker is already journaled.
    pub fn add_marker(&mut self, t: f64) -> bool {
        if !t.is_finite() || self.markers.iter().any(|m| (m - t).abs() < SAME_MOMENT) {
            return false;
        }
        self.markers.push(t);
        true
    }

    /// Returns false for a blank note or one already journaled.
    pub fn add_note(&mut self, t: f64, text: &str) -> bool {
        let text = text.trim();
        if text.is_empty() || !t.is_finite() || self.notes.iter().any(|n| same_note(n, t, text)) {
            return false;
        }
        self.notes.push(TypedNote { t, text: text.to_string() });
        true
    }

    /// The webview's extras plus whatever only the journal has, without duplicates.
    /// Markers and notes come out in time order.
    pub fn merge_into(&self, mut extras: RecordingExtras) -> RecordingExtras {
        let mut merged = ExtrasJournal::default();
        for m in extras.markers.iter().map(|m| m.t).chain(self.markers.iter().copied()) {
            merged.add_marker(m);
        }
        for n in extras.notes.iter().chain(self.notes.iter()) {
            merged.add_note(n.t, &n.text);
        }
        merged.markers.sort_by(|a, b| a.total_cmp(b));
        merged.notes.sort_by(|a, b| a.t.total_cmp(&b.t));
        extras.markers = merged.markers.into_iter().map(|t| Marker { t }).collect();
        extras.notes = merged.notes;
        extras
    }

    pub fn write_to(&self, folder: &Path) -> std::io::Result<()> {
        let tmp = folder.join(format!("{JOURNAL_FILE}.tmp"));
        std::fs::write(&tmp, serde_json::to_vec(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, folder.join(JOURNAL_FILE))
    }

    pub fn read_from(folder: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(folder.join(JOURNAL_FILE)).ok()?).ok()
    }
}

fn same_note(n: &TypedNote, t: f64, text: &str) -> bool {
    (n.t - t).abs() < SAME_MOMENT && n.text.trim() == text
}

struct Live {
    journal: ExtrasJournal,
    /// Where the take's meeting folder is, once known; the file mirror goes here.
    folder: Option<PathBuf>,
    /// The calendar event this take was started for (a reminder's Record, the Home "Today"
    /// row). Written onto the meeting row when the take is saved (`api_save_transcript`).
    calendar_event: Option<CalendarEventLink>,
}

static LIVE: Mutex<Live> = Mutex::new(Live {
    journal: ExtrasJournal { markers: Vec::new(), notes: Vec::new() },
    folder: None,
    calendar_event: None,
});

/// A new recording: forget the last one's journal.
pub fn reset() {
    let mut live = LIVE.lock().unwrap();
    live.journal = ExtrasJournal::default();
    live.folder = None;
    live.calendar_event = None;
}

/// Remembers which calendar event the running take is for. Call after the start succeeded
/// (a new start clears it).
pub fn set_calendar_event(link: Option<CalendarEventLink>) {
    LIVE.lock().unwrap().calendar_event = link;
}

/// The calendar event the take was started for, handed over once: the save that creates the
/// meeting row takes it, so a later import cannot inherit it.
pub fn take_calendar_event() -> Option<CalendarEventLink> {
    LIVE.lock().unwrap().calendar_event.take()
}

/// Journals a marker or note. `folder` is the meeting folder when disk may be written now
/// (None while held for consent, or before the folder exists): then it stays in memory.
pub fn record(folder: Option<PathBuf>, add: impl FnOnce(&mut ExtrasJournal) -> bool) {
    let mut live = LIVE.lock().unwrap();
    if folder.is_some() {
        live.folder = folder;
    }
    if !add(&mut live.journal) {
        return;
    }
    if let Some(dir) = live.folder.clone() {
        if let Err(e) = live.journal.write_to(&dir) {
            log::warn!("Could not journal markers and notes to {}: {e}", dir.display());
        }
    }
}

/// Consent given: what waited in memory goes to disk.
pub fn flush(folder: Option<PathBuf>) {
    record(folder, |_| false);
    let live = LIVE.lock().unwrap();
    if let (Some(dir), false) = (live.folder.as_ref(), live.journal.is_empty()) {
        let _ = live.journal.write_to(dir);
    }
}

/// The take is thrown away.
pub fn discard() {
    let live = LIVE.lock().unwrap();
    if let Some(dir) = &live.folder {
        let _ = std::fs::remove_file(dir.join(JOURNAL_FILE));
    }
    drop(live);
    reset();
}

/// The recording is saved as a meeting: merges the journal into `extras` and retires it.
pub fn take_merged(extras: RecordingExtras) -> RecordingExtras {
    let mut live = LIVE.lock().unwrap();
    let merged = live.journal.merge_into(extras);
    if let Some(dir) = &live.folder {
        let _ = std::fs::remove_file(dir.join(JOURNAL_FILE));
    }
    live.journal = ExtrasJournal::default();
    live.folder = None;
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::recording_extras::Gap;

    fn extras(markers: &[f64], notes: &[(f64, &str)]) -> RecordingExtras {
        RecordingExtras {
            markers: markers.iter().map(|&t| Marker { t }).collect(),
            notes: notes.iter().map(|&(t, text)| TypedNote { t, text: text.into() }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn the_calendar_event_is_handed_over_once_and_cleared_by_reset() {
        set_calendar_event(CalendarEventLink::parse("evt-9", "apple"));
        assert_eq!(take_calendar_event().map(|l| l.id), Some("evt-9".to_string()));
        assert!(take_calendar_event().is_none());
        set_calendar_event(CalendarEventLink::parse("evt-10", "google"));
        reset();
        assert!(take_calendar_event().is_none());
    }

    #[test]
    fn the_same_marker_or_note_is_journaled_once() {
        let mut j = ExtrasJournal::default();
        assert!(j.add_marker(12.5));
        assert!(!j.add_marker(12.5));
        assert!(j.add_note(30.0, "  price  "));
        assert!(!j.add_note(30.0, "price"));
        assert!(j.add_note(31.0, "price"));
        assert!(!j.add_note(40.0, "   "));
        assert!(!j.add_marker(f64::NAN));
        assert_eq!((j.markers.len(), j.notes.len()), (1, 2));
    }

    #[test]
    fn merging_adds_what_the_webview_lost_and_never_duplicates() {
        let mut j = ExtrasJournal::default();
        j.add_marker(10.0);
        j.add_marker(50.0);
        j.add_note(20.0, "kept");
        j.add_note(60.0, "only in the journal");

        // The webview reloaded and only remembers some of it.
        let merged = j.merge_into(extras(&[50.0, 30.0], &[(20.0, "kept"), (5.0, "only in the webview")]));
        assert_eq!(merged.markers.iter().map(|m| m.t).collect::<Vec<_>>(), vec![10.0, 30.0, 50.0]);
        assert_eq!(
            merged.notes.iter().map(|n| (n.t, n.text.as_str())).collect::<Vec<_>>(),
            vec![(5.0, "only in the webview"), (20.0, "kept"), (60.0, "only in the journal")]
        );
    }

    #[test]
    fn merging_twice_is_stable_and_keeps_the_rest_of_the_extras() {
        let mut j = ExtrasJournal::default();
        j.add_marker(1.0);
        let mut base = extras(&[1.0], &[]);
        base.gaps.push(Gap { t: 2.0, duration: 3.0, reason: "call".into() });
        let once = j.merge_into(base);
        let twice = j.merge_into(once.clone());
        assert_eq!(once, twice);
        assert_eq!(once.gaps.len(), 1);
    }

    #[test]
    fn the_journal_survives_a_round_trip_through_the_meeting_folder() {
        let dir = std::env::temp_dir().join(format!("skjald-journal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut j = ExtrasJournal::default();
        j.add_marker(7.0);
        j.add_note(8.0, "hello");
        j.write_to(&dir).unwrap();
        assert_eq!(ExtrasJournal::read_from(&dir), Some(j));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
