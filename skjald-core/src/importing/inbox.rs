//! Files sent to Skjald from another app (iOS "Open in" / Share, macOS Open With).
//!
//! A file is validated by extension, copied into `<root>/<id>/<name>` (an iOS Inbox file is
//! moved instead: it is already ours and would otherwise pile up), and remembered as the
//! pending path. The UI *takes* the path (`take_pending`), so a cold launch (event before any
//! listener) and a warm one (event while recording) go the same way. The inbox copy is removed
//! once the import has run (`discard_if_inbox`), when the sheet closes without importing, and
//! at launch (`sweep`). Everything here takes the inbox `root` explicitly: the host decides
//! where its cache lives.

use super::transcript::is_transcript_extension;
use crate::audio_files::AUDIO_EXTENSIONS;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The last opened file, until the UI takes it.
static PENDING: Mutex<Option<String>> = Mutex::new(None);

/// Pure: can the importer read a file called `name` (by extension)?
pub fn accepts_file_name(name: &str) -> bool {
    match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some(ext) => {
            let ext = ext.to_lowercase();
            AUDIO_EXTENSIONS.contains(&ext.as_str()) || is_transcript_extension(&ext)
        }
        None => false,
    }
}

/// Pure: a file name that is safe as one path component.
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c == '/' || c == '\\' || c == ':' || c.is_control() { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    if cleaned.is_empty() {
        "import".to_string()
    } else {
        cleaned
    }
}

/// Pure: is `path` under `dir` (lexically, no `..` escape)?
pub fn is_inside(dir: &Path, path: &Path) -> bool {
    path.starts_with(dir) && !path.components().any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Pure: iOS puts a file shared to the app in `Documents/Inbox` or `tmp/<bundle>-Inbox`.
/// Such a file is the app's own copy, so it may be moved and deleted.
pub fn is_app_inbox_file(path: &Path) -> bool {
    path.parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map_or(false, |n| n == "Inbox" || n.ends_with("-Inbox"))
}

/// Takes the pending path (once).
pub fn take_pending() -> Option<String> {
    PENDING.lock().ok().and_then(|mut p| p.take())
}

pub fn set_pending(path: String) {
    if let Ok(mut p) = PENDING.lock() {
        *p = Some(path);
    }
}

/// Removes the inbox copy at `path`, if it is one (anything else is never touched).
pub fn discard_if_inbox(root: &Path, path: &str) {
    let path = Path::new(path);
    if !is_inside(root, path) || path == root {
        return;
    }
    // <root>/<id>/<name>: remove the id folder.
    if let Some(folder) = path.parent().filter(|f| *f != root && is_inside(root, f)) {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// Launch sweep: nothing is importing yet, so every leftover is stale.
pub fn sweep(root: &Path) {
    let _ = std::fs::remove_dir_all(root);
}

/// Copies (or, for the app's own iOS Inbox file, moves) `source` into a fresh folder under `root`.
pub fn bring_in(root: &Path, source: &Path) -> Result<PathBuf, String> {
    let name = source.file_name().and_then(|n| n.to_str()).unwrap_or("import");
    let folder = root.join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let dest = folder.join(safe_file_name(name));
    if cfg!(target_os = "ios") && is_app_inbox_file(source) && std::fs::rename(source, &dest).is_ok() {
        return Ok(dest);
    }
    std::fs::copy(source, &dest).map_err(|e| e.to_string())?;
    if cfg!(target_os = "ios") && is_app_inbox_file(source) {
        let _ = std::fs::remove_file(source);
    }
    Ok(dest)
}

/// A file arrived from another app: if it is importable, bring it in, remember it as pending
/// and return its new path. `Err` is a message for the person ("cannot import that file").
pub fn accept_opened_file(root: &Path, source: &Path) -> Result<String, String> {
    let name = source.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if !accepts_file_name(name) {
        return Err("Skjald cannot import that kind of file.".to_string());
    }
    let dest = bring_in(root, source)?;
    let path = dest.to_string_lossy().to_string();
    set_pending(path.clone());
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_audio_video_and_transcripts() {
        for n in ["a.m4a", "Voice Memo.M4A", "x.caf", "x.mp3", "x.wav", "x.aac", "x.mp4", "x.mov", "t.txt", "t.srt", "t.vtt"] {
            assert!(accepts_file_name(n), "{n}");
        }
        for n in ["a.pdf", "a", "a.png", ".m4a.zip", "m4a"] {
            assert!(!accepts_file_name(n), "{n}");
        }
    }

    #[test]
    fn file_names_are_one_safe_component() {
        assert!(!safe_file_name("../../etc/passwd.m4a").contains('/'));
        assert!(!safe_file_name("../../etc/passwd.m4a").starts_with('.'));
        assert!(!safe_file_name("a/b\\c:d.m4a").contains(['/', '\\', ':']));
        assert_eq!(safe_file_name("   "), "import");
        assert_eq!(safe_file_name(".hidden.m4a"), "hidden.m4a");
    }

    #[test]
    fn inside_rejects_escapes() {
        let root = Path::new("/c/import-inbox");
        assert!(is_inside(root, Path::new("/c/import-inbox/id/a.m4a")));
        assert!(!is_inside(root, Path::new("/c/other/a.m4a")));
        assert!(!is_inside(root, Path::new("/c/import-inbox/../x/a.m4a")));
    }

    #[test]
    fn recognises_the_ios_inbox() {
        assert!(is_app_inbox_file(Path::new("/var/mobile/Containers/Data/Application/X/Documents/Inbox/a.m4a")));
        assert!(is_app_inbox_file(Path::new("/var/x/tmp/skjald.vaerksted.ai-Inbox/a.m4a")));
        assert!(!is_app_inbox_file(Path::new("/Users/me/Downloads/a.m4a")));
    }

    /// One test for everything touching the process-wide pending slot, so they cannot race.
    #[test]
    fn accepting_a_file_sets_pending_once_and_discard_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("memo.m4a");
        std::fs::write(&src, b"abc").unwrap();
        let root = dir.path().join("import-inbox");

        let path = accept_opened_file(&root, &src).unwrap();
        assert!(is_inside(&root, Path::new(&path)));
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        assert!(src.exists(), "a file off iOS is copied, the original is left alone");
        assert_eq!(take_pending().as_deref(), Some(path.as_str()));
        assert_eq!(take_pending(), None);

        let other = dir.path().join("keep.m4a");
        std::fs::write(&other, b"x").unwrap();
        discard_if_inbox(&root, other.to_str().unwrap());
        assert!(other.exists(), "anything outside the inbox is never touched");
        discard_if_inbox(&root, &path);
        assert!(!Path::new(&path).exists());

        let pdf = dir.path().join("a.pdf");
        std::fs::write(&pdf, b"x").unwrap();
        assert!(accept_opened_file(&root, &pdf).is_err());
        assert_eq!(take_pending(), None);

        sweep(&root);
        assert!(!root.exists());
    }
}
