//! What an erasure does to a session's folder on disk.
//!
//! Every function refuses a folder that is not strictly inside one of the
//! recordings roots, like retention and session delete do: a path read from the
//! database is never trusted on its own.

use super::matching::{scrub, scrub_file_name, scrub_json_value, Needle};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// A transcript line an erasure deleted, as the on-disk files still have it.
#[derive(Debug, Clone, PartialEq)]
pub struct RemovedLine {
    pub text: String,
    pub start: Option<f64>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct FileReport {
    /// Files whose content changed.
    pub rewritten: usize,
    /// The folder's new path when its name held the name and it was renamed.
    pub new_folder: Option<PathBuf>,
}

/// Removes segments from every array in `value` that are one of `removed`
/// (same text; same start time when the segment has one). Returns how many.
fn remove_lines(value: &mut Value, removed: &[RemovedLine]) -> usize {
    match value {
        Value::Array(items) => {
            let before = items.len();
            items.retain(|item| !is_removed(item, removed));
            let mut n = before - items.len();
            for item in items.iter_mut() {
                n += remove_lines(item, removed);
            }
            n
        }
        Value::Object(map) => map.values_mut().map(|v| remove_lines(v, removed)).sum(),
        _ => 0,
    }
}

fn is_removed(item: &Value, removed: &[RemovedLine]) -> bool {
    let Some(obj) = item.as_object() else { return false };
    let Some(text) = obj.get("text").and_then(|t| t.as_str()) else { return false };
    let start = obj.get("audio_start_time").and_then(|s| s.as_f64());
    removed.iter().any(|r| {
        r.text.trim() == text.trim()
            && match (r.start, start) {
                (Some(a), Some(b)) => (a - b).abs() < 0.05,
                _ => true,
            }
    })
}

/// Writes through a temp file so a crash never leaves a half-written transcript.
fn write_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let temp = path.with_file_name(format!(".{name}.erasing"));
    std::fs::write(&temp, content)?;
    std::fs::rename(&temp, path)
}

fn unique_sibling(path: &Path, wanted: &str) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut candidate = parent.join(wanted);
    let mut n = 2;
    while candidate.exists() {
        candidate = parent.join(format!("{wanted} {n}"));
        n += 1;
    }
    candidate
}

/// Takes `removed` lines and every mention of the name out of a session
/// folder's JSON and markdown files, renames files and the folder itself when
/// their names hold the name, and reports the folder's new path. Audio is left
/// alone (it cannot be edited; only a whole-session delete removes it).
///
/// Safe to run again: a second run finds nothing to change. If an earlier run
/// renamed the folder but died before the database learned the new path, the
/// renamed folder is found and reported.
pub fn rewrite_session_folder(folder: &Path, roots: &[PathBuf], needle: &Needle, removed: &[RemovedLine]) -> FileReport {
    let mut report = FileReport::default();

    // The folder may already have been renamed by an interrupted run.
    let mut folder = folder.to_path_buf();
    if !folder.exists() {
        if let Some(new) = folder
            .file_name()
            .and_then(|n| scrub_file_name(&n.to_string_lossy(), needle))
            .map(|n| folder.with_file_name(n))
            .filter(|p| p.exists())
        {
            report.new_folder = Some(new.clone());
            folder = new;
        } else {
            return report;
        }
    }
    if !super::inside_roots(&folder, roots) {
        log::warn!("erasure: not touching {:?}, outside the recordings folders", folder);
        return report;
    }

    let Ok(entries) = std::fs::read_dir(&folder) else { return report };
    let paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();

    for path in &paths {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext != "json" && ext != "md" {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(path) else { continue };
        let next = if ext == "json" {
            match serde_json::from_str::<Value>(&raw) {
                Ok(mut value) => {
                    let gone = remove_lines(&mut value, removed);
                    let hits = scrub_json_value(&mut value, needle);
                    if gone + hits == 0 {
                        None
                    } else {
                        serde_json::to_string_pretty(&value).ok()
                    }
                }
                Err(_) => Some(scrub(&raw, needle)).filter(|(_, n)| *n > 0).map(|(s, _)| s),
            }
        } else {
            Some(scrub(&raw, needle)).filter(|(_, n)| *n > 0).map(|(s, _)| s)
        };
        if let Some(next) = next {
            match write_atomic(path, &next) {
                Ok(()) => report.rewritten += 1,
                Err(e) => log::warn!("erasure: could not rewrite {:?}: {}", path, e),
            }
        }
    }

    // Files named after the person (an imported "Interview Bergman.m4a").
    for path in &paths {
        let Some(new_name) = path.file_name().and_then(|n| scrub_file_name(&n.to_string_lossy(), needle)) else {
            continue;
        };
        let target = unique_sibling(path, &new_name);
        if let Err(e) = std::fs::rename(path, &target) {
            log::warn!("erasure: could not rename {:?}: {}", path, e);
        }
    }

    // The folder itself.
    if let Some(new_name) = folder.file_name().and_then(|n| scrub_file_name(&n.to_string_lossy(), needle)) {
        let target = unique_sibling(&folder, &new_name);
        match std::fs::rename(&folder, &target) {
            Ok(()) => report.new_folder = Some(target),
            Err(e) => log::warn!("erasure: could not rename {:?}: {}", folder, e),
        }
    }
    report
}

/// Deletes a session's folder, recordings included, if it is inside the roots.
/// True when nothing is left there afterwards.
pub fn delete_session_folder(folder: &Path, roots: &[PathBuf]) -> bool {
    if !folder.exists() {
        return true;
    }
    if !super::inside_roots(folder, roots) {
        log::warn!("erasure: not removing {:?}, outside the recordings folders", folder);
        return false;
    }
    match std::fs::remove_dir_all(folder) {
        Ok(()) => true,
        Err(e) => {
            log::warn!("erasure: could not remove {:?}: {}", folder, e);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skjald-erasure-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn needle() -> Needle {
        Needle::new("Bergman").unwrap()
    }

    #[test]
    fn scrubs_json_and_markdown_and_drops_removed_segments() {
        let root = tmp();
        let folder = root.join("Standup");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("transcripts.json"),
            serde_json::json!({"segments": [
                {"id": "a", "text": "I am Bergman and I agree", "audio_start_time": 1.0},
                {"id": "b", "text": "We ship on Friday, Bergman said", "audio_start_time": 5.0},
                {"id": "c", "text": "Ok", "audio_start_time": 9.0},
            ]})
            .to_string(),
        )
        .unwrap();
        std::fs::write(folder.join("metadata.json"), r#"{"meeting_name":"Call with Bergman"}"#).unwrap();
        std::fs::write(folder.join("meeting.md"), "# Bergman\n\nBergman agreed").unwrap();
        std::fs::write(folder.join("audio.mp4"), b"Bergman").unwrap();

        let removed = vec![RemovedLine { text: "I am Bergman and I agree".into(), start: Some(1.0) }];
        let r = rewrite_session_folder(&folder, &[root.clone()], &needle(), &removed);

        assert_eq!(r.rewritten, 3);
        assert_eq!(r.new_folder, None);
        let t = std::fs::read_to_string(folder.join("transcripts.json")).unwrap();
        assert!(!t.contains("Bergman"), "{t}");
        assert!(!t.contains("I am"), "the removed line is gone: {t}");
        assert!(t.contains("[removed] said") && t.contains("\"Ok\""));
        assert!(!std::fs::read_to_string(folder.join("meeting.md")).unwrap().contains("Bergman"));
        assert!(!std::fs::read_to_string(folder.join("metadata.json")).unwrap().contains("Bergman"));
        // Audio is untouched.
        assert_eq!(std::fs::read(folder.join("audio.mp4")).unwrap(), b"Bergman");

        // Second run: nothing left to do.
        let again = rewrite_session_folder(&folder, &[root.clone()], &needle(), &removed);
        assert_eq!(again, FileReport::default());
    }

    #[test]
    fn same_text_at_another_time_is_kept() {
        let root = tmp();
        let folder = root.join("s");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("transcripts.json"),
            serde_json::json!({"segments": [
                {"text": "Yes.", "audio_start_time": 1.0},
                {"text": "Yes.", "audio_start_time": 50.0},
            ]})
            .to_string(),
        )
        .unwrap();
        rewrite_session_folder(
            &folder,
            &[root.clone()],
            &needle(),
            &[RemovedLine { text: "Yes.".into(), start: Some(50.0) }],
        );
        let v: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("transcripts.json")).unwrap()).unwrap();
        assert_eq!(v["segments"].as_array().unwrap().len(), 1);
        assert_eq!(v["segments"][0]["audio_start_time"], 1.0);
    }

    #[test]
    fn renames_folder_and_files_named_after_the_person_and_resumes() {
        let root = tmp();
        let folder = root.join("Interview Bergman");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Bergman.m4a"), b"x").unwrap();
        std::fs::write(folder.join("metadata.json"), r#"{"audio_file":"Bergman.m4a"}"#).unwrap();

        let r = rewrite_session_folder(&folder, &[root.clone()], &needle(), &[]);
        let new = r.new_folder.clone().unwrap();
        assert_eq!(new, root.join("Interview [removed]"));
        assert!(new.join("[removed].m4a").exists());
        assert!(!folder.exists());
        assert!(std::fs::read_to_string(new.join("metadata.json")).unwrap().contains("[removed].m4a"));

        // The database still has the old path (the run died before updating it).
        let again = rewrite_session_folder(&folder, &[root.clone()], &needle(), &[]);
        assert_eq!(again.new_folder, Some(new));
    }

    #[test]
    fn nothing_outside_the_recordings_folders_is_touched() {
        let root = tmp();
        let elsewhere = tmp();
        std::fs::write(elsewhere.join("meeting.md"), "Bergman").unwrap();
        let r = rewrite_session_folder(&elsewhere, &[root.clone()], &needle(), &[]);
        assert_eq!(r, FileReport::default());
        assert_eq!(std::fs::read_to_string(elsewhere.join("meeting.md")).unwrap(), "Bergman");
        assert!(!delete_session_folder(&elsewhere, &[root.clone()]));
        assert!(elsewhere.exists());
        // The root itself is never deleted either.
        assert!(!delete_session_folder(&root, &[root.clone()]));
    }

    #[test]
    fn deletes_a_session_folder_inside_the_roots() {
        let root = tmp();
        let folder = root.join("s");
        std::fs::create_dir_all(folder.join(".checkpoints")).unwrap();
        std::fs::write(folder.join("audio.mp4"), b"x").unwrap();
        assert!(delete_session_folder(&folder, &[root.clone()]));
        assert!(!folder.exists());
        assert!(delete_session_folder(&folder, &[root]), "already gone counts as done");
    }
}
