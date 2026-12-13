//! Crash-safe journal of the live transcript. Each finished line is appended to
//! `transcript-lines.jsonl` in the take's folder the moment the transcriber produces it, so when
//! iOS kills the app mid take the words read so far are still beside the audio. There is no
//! meeting row until Stop (and nothing may be kept before consent), so the folder is where a take
//! lives until then; [`recover_take`](super::recover::recover_take) turns these lines into the
//! session's transcript and "Transcribe the rest" only reads the audio after the last one.
//!
//! One JSON object per line. A kill can cut the last line in half; [`read_from`] skips what it
//! cannot parse instead of refusing the whole file.

use std::io::Write;
use std::path::Path;

use super::save::SavedLine;

pub const LINES_FILE: &str = "transcript-lines.jsonl";

/// Adds `lines` to the end of the journal, creating the folder and the file when needed.
/// Written in one call, so a kill leaves whole lines and at worst one cut at the end.
pub fn append(folder: &Path, lines: &[SavedLine]) -> std::io::Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    let mut chunk = Vec::new();
    for line in lines {
        serde_json::to_writer(&mut chunk, line).map_err(std::io::Error::other)?;
        chunk.push(b'\n');
    }
    std::fs::create_dir_all(folder)?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(folder.join(LINES_FILE))?;
    file.write_all(&chunk)?;
    file.flush()
}

/// The lines journaled so far, in the order they were read. A missing file is no lines.
pub fn read_from(folder: &Path) -> Vec<SavedLine> {
    let Ok(text) = std::fs::read_to_string(folder.join(LINES_FILE)) else { return Vec::new() };
    text.lines().filter_map(|l| serde_json::from_str::<SavedLine>(l).ok()).collect()
}

/// Retires the journal once the take is saved as a session.
pub fn remove(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(LINES_FILE));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, start: f64) -> SavedLine {
        SavedLine {
            text: text.to_string(),
            timestamp: "10:00:00".to_string(),
            audio_start_time: start,
            audio_end_time: start + 2.0,
            duration: 2.0,
            confidence: Some(0.8),
            uncertain_word: Some("høj".to_string()),
            uncertain_start: Some(1),
            uncertain_end: Some(4),
        }
    }

    #[test]
    fn lines_round_trip_in_order_across_appends() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Take_2026-12-13_10-00");
        append(&folder, &[line("først", 0.0), line("så", 2.0)]).unwrap();
        append(&folder, &[line("til sidst", 4.0)]).unwrap();
        let read = read_from(&folder);
        assert_eq!(read.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), vec!["først", "så", "til sidst"]);
        assert_eq!(read[0], line("først", 0.0));
        remove(&folder);
        assert!(read_from(&folder).is_empty());
    }

    #[test]
    fn a_line_cut_by_a_kill_is_skipped_and_the_rest_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        append(dir.path(), &[line("whole", 0.0)]).unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(dir.path().join(LINES_FILE)).unwrap();
        f.write_all(b"{\"text\":\"cut in ha").unwrap();
        let read = read_from(dir.path());
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].text, "whole");
    }

    #[test]
    fn nothing_to_append_creates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("none");
        append(&folder, &[]).unwrap();
        assert!(!folder.exists());
    }
}
