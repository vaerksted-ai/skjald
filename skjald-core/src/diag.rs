//! A small diagnostics log on the device: events and errors, one line each, so that "it failed" can be looked into
//! afterwards. Nothing leaves the device unless the person shares the file (Settings > Diagnostics).
//!
//! **What goes in it:** what happened and when (an engine loaded or freed, a write-up failed and the error the person
//! saw, the app's memory around a heavy step). **What must not:** meeting text, titles, names, audio. Callers pass a short
//! description; [`note`] flattens it to one line and cuts it at [`MAX_LINE`] characters, so a long error or a model's reply
//! cannot fill the file. The file is capped ([`MAX_BYTES`]) and keeps one older generation.

use chrono::Utc;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Longest message kept, in characters.
pub const MAX_LINE: usize = 300;
/// The file is moved aside (to `skjald.log.1`) once it passes this size.
pub const MAX_BYTES: u64 = 256 * 1024;

const FILE: &str = "skjald.log";

static PATH: OnceLock<PathBuf> = OnceLock::new();
static WRITE: Mutex<()> = Mutex::new(());

/// Where the log lives: `<app data>/logs/skjald.log`. Call once with the app data directory; later calls are ignored.
pub fn init(data_dir: &Path) {
    let dir = data_dir.join("logs");
    let _ = fs::create_dir_all(&dir);
    let _ = PATH.set(dir.join(FILE));
}

/// The log file, once [`init`] has run.
pub fn path() -> Option<PathBuf> {
    PATH.get().cloned()
}

/// One line: a UTC time, a category (`engine`, `outcome`, `memory` ...) and the message.
pub fn note(category: &str, message: &str) {
    let Some(path) = PATH.get() else { return };
    let line = format_line(&Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(), category, message);
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    rotate_if_needed(path);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

/// The text of the log, oldest first (the older generation, then the current one). Empty when there is none.
pub fn read() -> String {
    let Some(path) = PATH.get() else { return String::new() };
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let older = fs::read_to_string(older_path(path)).unwrap_or_default();
    let current = fs::read_to_string(path).unwrap_or_default();
    format!("{older}{current}")
}

/// Writes the whole log to one file, `<app data>/logs/skjald-diagnostics.txt`, and returns its path: what Share sends.
pub fn export() -> Option<PathBuf> {
    let path = PATH.get()?;
    let target = path.with_file_name("skjald-diagnostics.txt");
    let text = read();
    fs::write(&target, if text.is_empty() { "The diagnostics log is empty.\n".to_string() } else { text }).ok()?;
    Some(target)
}

/// Deletes the log (both generations).
pub fn clear() {
    let Some(path) = PATH.get() else { return };
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let _ = fs::remove_file(older_path(path));
    let _ = fs::remove_file(path);
}

fn older_path(path: &Path) -> PathBuf {
    path.with_extension("log.1")
}

fn rotate_if_needed(path: &Path) {
    if fs::metadata(path).map(|m| m.len()).unwrap_or(0) > MAX_BYTES {
        let _ = fs::rename(path, older_path(path));
    }
}

/// `"<time> [<category>] <message>\n"`, the message on one line and cut at [`MAX_LINE`] characters.
fn format_line(time: &str, category: &str, message: &str) -> String {
    let flat: String = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = if flat.chars().count() > MAX_LINE {
        let head: String = flat.chars().take(MAX_LINE).collect();
        format!("{head}...")
    } else {
        flat
    };
    let category: String = category.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
    format!("{time} [{category}] {cut}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_has_a_time_a_category_and_one_line_of_message() {
        assert_eq!(format_line("T", "engine", "loaded\nin 4.1 s"), "T [engine] loaded in 4.1 s\n");
    }

    #[test]
    fn a_long_message_is_cut_so_it_cannot_fill_the_file() {
        let line = format_line("T", "outcome", &"x".repeat(MAX_LINE * 3));
        assert_eq!(line, format!("T [outcome] {}...\n", "x".repeat(MAX_LINE)));
    }

    #[test]
    fn the_category_cannot_break_the_line() {
        assert_eq!(format_line("T", "a b]\n[c", "m"), "T [abc] m\n");
    }

    #[test]
    fn the_log_is_written_read_rotated_and_cleared() {
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let file = path().expect("initialised");
        assert!(file.starts_with(dir.path().join("logs")));
        clear();
        assert_eq!(read(), "");

        note("engine", "hviske loaded in 4.1 s");
        note("outcome", "failed: Unable to create the llama context");
        let text = read();
        assert!(text.contains("[engine] hviske loaded in 4.1 s") && text.contains("[outcome] failed"));
        assert_eq!(text.lines().count(), 2);

        // Past the cap the file is moved aside and a new one starts; reading still returns both, oldest first.
        fs::write(&file, "x".repeat(MAX_BYTES as usize + 1)).unwrap();
        note("engine", "after rotation");
        assert!(older_path(&file).exists());
        let text = read();
        assert!(text.starts_with('x') && text.trim_end().ends_with("after rotation"));
        assert!(fs::metadata(&file).unwrap().len() < MAX_BYTES, "the new file is small");

        let exported = export().expect("the export is written");
        assert!(fs::read_to_string(&exported).unwrap().trim_end().ends_with("after rotation"));

        clear();
        assert_eq!(read(), "");
        assert!(!file.exists() && !older_path(&file).exists());
        assert_eq!(fs::read_to_string(export().unwrap()).unwrap(), "The diagnostics log is empty.\n");
    }

    #[test]
    fn multibyte_text_is_cut_on_a_character() {
        let line = format_line("T", "x", &"\u{e6}".repeat(MAX_LINE + 5));
        assert!(line.ends_with("...\n") && line.chars().filter(|c| *c == '\u{e6}').count() == MAX_LINE);
    }
}
