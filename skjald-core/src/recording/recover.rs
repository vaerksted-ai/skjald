//! Crash recovery: a take that never reached Stop.
//!
//! While recording, the engine keeps four things in the take's folder: a growing `audio.wav`
//! (its header is refreshed every few seconds), `extras-journal.json` (markers and notes),
//! `transcript-lines.jsonl` (each live line as it was read) and `take-info.json` (title, start time,
//! the calendar event, the consent record and the gaps).
//! There is no meeting row until Stop, so after a crash or a kill the folder is all that is left.
//! This module finds such folders, offers them, and turns one into a session (or deletes it).
//!
//! Transcribing the rest of the recovered audio is the host's next step (the same speech path as
//! "transcribe the rest", which reads only what comes after the last journaled line); [`recover_take`]
//! only makes the session, with the lines that were read before the kill, so Processing sees it as
//! partial until the transcript is whole.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration as ChronoDuration, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::database::repositories::recording_extras::{CalendarEventLink, ConsentRecord, Gap, RecordingExtras};
use super::journal::{ExtrasJournal, JOURNAL_FILE};
use super::lines;
use super::save::{save_take, SavedTake};
use super::wav::AUDIO_FILE;

pub const TAKE_INFO_FILE: &str = "take-info.json";
/// A take shorter than this is not worth offering (a tap on Record and straight back).
pub const MIN_RECOVER_SECONDS: f64 = 2.0;
/// Why the recovered session is partial, in the words Processing shows.
pub const RECOVERED_REASON: &str = "Skjald closed unexpectedly while this was recording.";

const HEADER_LEN: u64 = 44;
const SAMPLE_RATE_OFFSET: u64 = 24;

/// What the engine writes beside the audio so a crash does not lose who and what the take was.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TakeInfo {
    pub title: String,
    /// RFC3339.
    pub started_at: String,
    #[serde(default)]
    pub calendar_event: Option<CalendarEventLink>,
    #[serde(default)]
    pub consent: Option<ConsentRecord>,
    #[serde(default)]
    pub gaps: Vec<Gap>,
}

impl TakeInfo {
    pub fn write_to(&self, folder: &Path) -> std::io::Result<()> {
        let tmp = folder.join(format!("{TAKE_INFO_FILE}.tmp"));
        std::fs::write(&tmp, serde_json::to_vec(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, folder.join(TAKE_INFO_FILE))
    }

    pub fn read_from(folder: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(folder.join(TAKE_INFO_FILE)).ok()?).ok()
    }
}

/// A take that is on disk but was never saved as a session.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecoverableTake {
    /// The folder's name; what `recover_take` and `discard_take` are given.
    pub id: String,
    pub title: String,
    /// RFC3339.
    pub started_at: String,
    /// Seconds of audio that survived.
    pub saved_seconds: f64,
    pub markers: usize,
    pub notes: usize,
}

/// Makes a flushed-or-not WAV header describe what is actually in the file. The writer refreshes
/// the header every few seconds, so after a crash the file usually holds a little more than the
/// header says. Returns the seconds of audio, or `None` when this is not a WAV we wrote.
pub fn repair_wav(path: &Path) -> Option<f64> {
    let mut file = std::fs::OpenOptions::new().read(true).write(true).open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len < HEADER_LEN {
        return None;
    }
    let mut head = [0u8; HEADER_LEN as usize];
    file.read_exact(&mut head).ok()?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" || &head[36..40] != b"data" {
        return None;
    }
    file.seek(SeekFrom::Start(SAMPLE_RATE_OFFSET)).ok()?;
    let mut rate = [0u8; 4];
    file.read_exact(&mut rate).ok()?;
    let rate = u32::from_le_bytes(rate);
    if rate == 0 {
        return None;
    }
    // Whole 16-bit samples only: a write cut in half leaves one stray byte.
    let data = ((len - HEADER_LEN) / 2 * 2).min(u32::MAX as u64 - 36) as u32;
    file.seek(SeekFrom::Start(4)).ok()?;
    file.write_all(&(36 + data).to_le_bytes()).ok()?;
    file.seek(SeekFrom::Start(40)).ok()?;
    file.write_all(&data.to_le_bytes()).ok()?;
    file.set_len(HEADER_LEN + data as u64).ok()?;
    file.sync_all().ok()?;
    Some(data as f64 / 2.0 / rate as f64)
}

/// "Meeting - Oct 1, 10:00_2026-10-01_10-00[_2]" -> ("Meeting - Oct 1, 10:00", the moment).
/// The fallback for a folder with no `take-info.json` (a take from before it existed).
fn parse_folder_name(name: &str) -> (String, Option<DateTime<Utc>>) {
    let parts: Vec<&str> = name.split('_').collect();
    // [..title, date, time] or [..title, date, time, n]
    for end in [parts.len(), parts.len().saturating_sub(1)] {
        if end < 3 {
            continue;
        }
        let (date, time) = (parts[end - 2], parts[end - 1]);
        if let Ok(naive) = NaiveDateTime::parse_from_str(&format!("{date}_{time}"), "%Y-%m-%d_%H-%M") {
            return (parts[..end - 2].join("_"), Some(Utc.from_utc_datetime(&naive)));
        }
    }
    (name.to_string(), None)
}

fn file_started(path: &Path) -> Option<DateTime<Utc>> {
    let meta = std::fs::metadata(path).ok()?;
    let t = meta.created().or_else(|_| meta.modified()).ok()?;
    Some(DateTime::<Utc>::from(t))
}

/// Title and start of a take: `take-info.json`, else the folder's name, else the file's date.
fn identify(folder: &Path, info: Option<&TakeInfo>) -> (String, DateTime<Utc>) {
    let name = folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let (folder_title, folder_time) = parse_folder_name(&name);
    let title = info.map(|i| i.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or(folder_title);
    let started = info
        .and_then(|i| DateTime::parse_from_rfc3339(&i.started_at).ok())
        .map(|d| d.with_timezone(&Utc))
        .or(folder_time)
        .or_else(|| file_started(&folder.join(AUDIO_FILE)))
        .unwrap_or_else(Utc::now);
    (title, started)
}

/// Folders under `dir` that hold audio but are not a saved session. `saved` is every folder
/// path the database knows; `exclude` is the take being recorded now.
pub fn scan(dir: &Path, saved: &HashSet<String>, exclude: Option<&Path>) -> Vec<(RecoverableTake, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(RecoverableTake, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let folder = entry.path();
        let name = folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !folder.is_dir() || exclude.is_some_and(|e| e == folder) || saved.contains(&name) {
            continue;
        }
        let audio = folder.join(AUDIO_FILE);
        let Ok(meta) = std::fs::metadata(&audio) else { continue };
        // The header may be stale after a crash, so the length is the file's: 16 kHz mono 16-bit.
        let seconds = meta.len().saturating_sub(HEADER_LEN) as f64 / 2.0 / 16_000.0;
        if seconds < MIN_RECOVER_SECONDS {
            continue;
        }
        let info = TakeInfo::read_from(&folder);
        let (title, started) = identify(&folder, info.as_ref());
        let journal = ExtrasJournal::read_from(&folder).unwrap_or_default();
        found.push((
            RecoverableTake {
                id: name,
                title,
                started_at: started.to_rfc3339(),
                saved_seconds: seconds,
                markers: journal.markers.len(),
                notes: journal.notes.len(),
            },
            folder,
        ));
    }
    found.sort_by(|a, b| a.0.started_at.cmp(&b.0.started_at).then(a.0.id.cmp(&b.0.id)));
    found
}

/// The name of every folder a session points at. Names, not paths: the app's container path can
/// change between launches, the folder's own name (title and start time) does not.
pub async fn saved_folders(pool: &SqlitePool) -> HashSet<String> {
    sqlx::query_as::<_, (String,)>("SELECT folder_path FROM meetings WHERE folder_path IS NOT NULL")
        .fetch_all(pool)
        .await
        .map(|rows| {
            rows.into_iter()
                .filter_map(|(p,)| Path::new(&p).file_name().map(|n| n.to_string_lossy().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// Turns an unfinished take into a session: repairs the audio header, restores the markers, notes,
/// consent record, gaps and calendar link, and saves it with the lines that were read before the
/// kill (it still reads as partial, so the host transcribes what is left). Returns the new session's id.
pub async fn recover_take(pool: &SqlitePool, folder: &Path) -> Result<String, String> {
    let audio = folder.join(AUDIO_FILE);
    let seconds = repair_wav(&audio).ok_or("The recording's audio could not be read.")?;
    if seconds < MIN_RECOVER_SECONDS {
        return Err("There is nothing to recover: the recording was too short.".to_string());
    }
    let info = TakeInfo::read_from(folder);
    let (title, started) = identify(folder, info.as_ref());
    let ended = started + ChronoDuration::milliseconds((seconds * 1000.0) as i64);
    let journal = ExtrasJournal::read_from(folder).unwrap_or_default();
    let read_lines = lines::read_from(folder);
    let info = info.unwrap_or_default();
    let extras = journal.merge_into(RecordingExtras { consent: info.consent, gaps: info.gaps, ..Default::default() });
    let id = save_take(
        pool,
        SavedTake {
            title,
            folder_path: Some(folder.to_string_lossy().to_string()),
            platform: None,
            started_at: started.to_rfc3339(),
            ended_at: ended.to_rfc3339(),
            lines: read_lines,
            extras,
            calendar_event: info.calendar_event,
            transcription_error: Some(RECOVERED_REASON.to_string()),
            speech: Default::default(),
        },
    )
    .await?;
    let _ = std::fs::remove_file(folder.join(JOURNAL_FILE));
    let _ = std::fs::remove_file(folder.join(TAKE_INFO_FILE));
    lines::remove(folder);
    Ok(id)
}

/// Deletes an unfinished take's folder. Refuses anything that is not a real folder directly inside
/// `root`: a path with `..` in it, or a link that points elsewhere, is resolved first and refused
/// when it does not end up there, and nothing is deleted.
pub fn discard_take(root: &Path, folder: &Path) -> Result<(), String> {
    let gone = || "That recording is not here any more.".to_string();
    let (Ok(root), Ok(real)) = (root.canonicalize(), folder.canonicalize()) else { return Err(gone()) };
    // `is_dir` on the metadata of the path itself is false for a link, so a link is never followed.
    let is_plain_dir = std::fs::symlink_metadata(folder).map(|m| m.is_dir()).unwrap_or(false);
    if real.parent() != Some(root.as_path()) || !is_plain_dir {
        return Err(gone());
    }
    std::fs::remove_dir_all(&real).map_err(|e| format!("Could not delete the recording: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partial::probe_audio_duration;
    use crate::recording::wav::WavWriter;
    use crate::test_support::test_pool;

    /// A take as a crash leaves it: the header was last refreshed after 3 s, 5 s were written,
    /// and the last write was cut in half.
    fn crashed_take(root: &Path, name: &str) -> PathBuf {
        let folder = root.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(AUDIO_FILE);
        let mut w = WavWriter::create(&path, 16_000).unwrap();
        w.write_samples(&vec![0.2; 16_000 * 3]).unwrap();
        w.flush().unwrap();
        w.write_samples(&vec![0.2; 16_000 * 2]).unwrap(); // never flushed: the header still says 3 s
        drop(w);
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&[1u8]).unwrap();
        let mut journal = ExtrasJournal::default();
        journal.add_marker(1.5);
        journal.add_note(2.0, "price");
        journal.write_to(&folder).unwrap();
        TakeInfo {
            title: "Standup".into(),
            started_at: "2026-10-01T10:00:00+00:00".into(),
            calendar_event: CalendarEventLink::parse("evt-9", "apple"),
            consent: None,
            gaps: vec![Gap { t: 4.0, duration: 1.0, reason: "call".into() }],
        }
        .write_to(&folder)
        .unwrap();
        folder
    }

    #[test]
    fn a_truncated_wav_is_repaired_to_what_is_really_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let folder = crashed_take(dir.path(), "Standup_2026-10-01_10-00");
        let audio = folder.join(AUDIO_FILE);
        let before = probe_audio_duration(&audio).unwrap();
        assert!((before - 3.0).abs() < 0.01, "the stale header says 3 s, got {before}");
        let seconds = repair_wav(&audio).unwrap();
        assert!((seconds - 5.0).abs() < 0.01, "got {seconds}");
        assert!((probe_audio_duration(&audio).unwrap() - 5.0).abs() < 0.01);
        assert_eq!(std::fs::metadata(&audio).unwrap().len(), HEADER_LEN + 5 * 16_000 * 2, "the stray byte is gone");
    }

    #[test]
    fn a_file_that_is_not_our_wav_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("audio.wav");
        std::fs::write(&p, b"not a wav at all, but longer than a header is, to be sure of it").unwrap();
        assert_eq!(repair_wav(&p), None);
    }

    #[test]
    fn the_scan_offers_unsaved_takes_only() {
        let dir = tempfile::tempdir().unwrap();
        let crashed = crashed_take(dir.path(), "Standup_2026-10-01_10-00");
        crashed_take(dir.path(), "Saved_2026-10-01_09-00");
        let active = crashed_take(dir.path(), "Now_2026-10-01_11-00");
        let short = dir.path().join("Short_2026-10-01_08-00");
        std::fs::create_dir_all(&short).unwrap();
        WavWriter::create(&short.join(AUDIO_FILE), 16_000).unwrap().finish().unwrap();
        std::fs::create_dir_all(dir.path().join("Empty_2026-10-01_07-00")).unwrap();

        let found = scan(dir.path(), &HashSet::from(["Saved_2026-10-01_09-00".to_string()]), Some(&active));
        assert_eq!(found.len(), 1);
        let (take, folder) = &found[0];
        assert_eq!(folder, &crashed);
        assert_eq!((take.title.as_str(), take.markers, take.notes), ("Standup", 1, 1));
        assert!((take.saved_seconds - 5.0).abs() < 0.05, "{}", take.saved_seconds);
        assert!(take.started_at.starts_with("2026-10-01T10:00:00"));
    }

    #[test]
    fn an_old_take_without_info_is_named_from_its_folder() {
        let (title, at) = parse_folder_name("Meeting - Oct 1, 10:00_2026-10-01_10-00_2");
        assert_eq!(title, "Meeting - Oct 1, 10:00");
        assert_eq!(at.unwrap().to_rfc3339(), "2026-10-01T10:00:00+00:00");
        let (title, at) = parse_folder_name("Plain_2026-10-01_10-00");
        assert_eq!((title.as_str(), at.is_some()), ("Plain", true));
        assert_eq!(parse_folder_name("no date here"), ("no date here".to_string(), None));
    }

    #[tokio::test]
    async fn recovering_makes_a_session_with_the_markers_notes_and_event() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        let folder = crashed_take(dir.path(), "Standup_2026-10-01_10-00");
        let id = recover_take(&pool, &folder).await.unwrap();

        let (title, lines, err): (String, i64, Option<String>) = sqlx::query_as(
            "SELECT m.title, (SELECT COUNT(*) FROM transcripts t WHERE t.meeting_id = m.id), m.transcription_error FROM meetings m WHERE m.id = ?",
        )
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!((title.as_str(), lines), ("Standup", 0));
        assert_eq!(err.as_deref(), Some(RECOVERED_REASON));
        let extras = crate::database::repositories::recording_extras::RecordingExtrasRepository::load(&pool, &id)
            .await
            .unwrap();
        assert_eq!((extras.markers.len(), extras.notes.len(), extras.gaps.len()), (1, 1, 1));
        assert_eq!(CalendarEventLink::load(&pool, &id).await.unwrap().map(|l| l.id), Some("evt-9".to_string()));

        // The audio is whole and readable, the take is no longer offered, the journal is gone.
        assert!((crate::partial::audio_duration_for_folder(&folder).unwrap() - 5.0).abs() < 0.05);
        assert!(scan(dir.path(), &saved_folders(&pool).await, None).is_empty());
        assert!(!folder.join(JOURNAL_FILE).exists());
    }

    #[tokio::test]
    async fn the_lines_read_before_the_kill_come_back_with_the_session() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        let folder = crashed_take(dir.path(), "Standup_2026-10-01_10-00");
        let line = |text: &str, start: f64| crate::recording::save::SavedLine {
            text: text.to_string(),
            timestamp: "10:00:05".to_string(),
            audio_start_time: start,
            audio_end_time: start + 2.0,
            duration: 2.0,
            confidence: Some(0.9),
            uncertain_word: None,
            uncertain_start: None,
            uncertain_end: None,
        };
        lines::append(&folder, &[line("first", 0.0), line("second", 2.0)]).unwrap();
        // The kill cut the third line in half.
        let mut f = std::fs::OpenOptions::new().append(true).open(folder.join(lines::LINES_FILE)).unwrap();
        f.write_all(b"{\"text\":\"thi").unwrap();

        let id = recover_take(&pool, &folder).await.unwrap();
        let texts: Vec<(String, f64)> = sqlx::query_as(
            "SELECT transcript, audio_end_time FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time",
        )
        .bind(&id)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(texts, vec![("first".to_string(), 2.0), ("second".to_string(), 4.0)]);
        // "Transcribe the rest" starts where the journaled lines end, not at the beginning.
        let info = crate::processing::get_processing_info(&pool, &id).await.unwrap();
        assert_eq!(info.transcribed_until, Some(4.0), "{info:?}");
        assert!(!folder.join(lines::LINES_FILE).exists(), "the journal is retired once saved");
    }

    #[test]
    fn discarding_deletes_the_folder_and_nothing_else() {
        // The recordings folder sits inside its own temp folder, so a path that climbs out of it
        // lands on something this test can check, never on the real temp folder.
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("recordings");
        std::fs::create_dir_all(&root).unwrap();
        let keep = outer.path().join("keep");
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::write(keep.join("precious.txt"), b"x").unwrap();
        let folder = crashed_take(&root, "Standup_2026-10-01_10-00");
        let other = crashed_take(&root, "Other_2026-10-01_11-00");

        assert!(discard_take(&root, &root.join("..")).is_err());
        assert!(discard_take(&root, &root.join("Standup_2026-10-01_10-00").join("..").join("..").join("keep")).is_err());
        assert!(discard_take(&root, &keep).is_err(), "a folder next to the recordings folder");
        assert!(discard_take(&root, &root).is_err(), "the recordings folder itself");
        assert!(discard_take(&root, &root.join("missing")).is_err());
        assert!(keep.join("precious.txt").exists());
        assert!(root.exists() && folder.exists() && other.exists());

        discard_take(&root, &folder).unwrap();
        assert!(!folder.exists());
        assert!(other.exists() && keep.join("precious.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_recordings_folder_is_not_followed() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("recordings");
        std::fs::create_dir_all(&root).unwrap();
        let keep = outer.path().join("keep");
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::write(keep.join("precious.txt"), b"x").unwrap();
        let other = crashed_take(&root, "Other_2026-10-01_11-00");
        std::os::unix::fs::symlink(&keep, root.join("link-out")).unwrap();
        std::os::unix::fs::symlink(&other, root.join("link-in")).unwrap();

        assert!(discard_take(&root, &root.join("link-out")).is_err());
        assert!(discard_take(&root, &root.join("link-in")).is_err(), "a link to another take");
        assert!(keep.join("precious.txt").exists());
        assert!(other.exists());
    }
}
