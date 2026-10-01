//! Files sent to Skjald from another app: iOS "Open in" / Share > Skjald, macOS Open With and
//! a drop on the Dock icon. The OS reports them as `RunEvent::Opened { urls }` (tao's
//! `application:openURL:options:` / `scene:openURLContexts:` on iOS, `application:openURLs:` on
//! macOS). Document types are declared in `Info.plist`; there is no app extension.
//!
//! A file URL is validated by extension, copied into `<cache>/import-inbox/<id>/<name>` (an iOS
//! Inbox file is moved instead: it is already ours and would otherwise pile up), and remembered
//! as the pending path. The webview is nudged with `import-file-opened`, and *takes* the path
//! with `import_take_pending_file`, so a cold launch (event before any listener) and a warm one
//! (event while the app is recording) go the same way. The inbox copy is removed once the import
//! has run (`discard_if_inbox`), when the sheet closes without importing, and at launch.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use log::{info, warn};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::audio::constants::AUDIO_EXTENSIONS;
use crate::audio::transcript_import::is_transcript_extension;

const INBOX_DIR: &str = "import-inbox";

/// The last opened file, until the webview takes it.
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

fn inbox_root<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    app.path().app_cache_dir().ok().map(|d| d.join(INBOX_DIR))
}

/// Takes the pending path (once).
pub fn take_pending() -> Option<String> {
    PENDING.lock().ok().and_then(|mut p| p.take())
}

fn set_pending(path: String) {
    if let Ok(mut p) = PENDING.lock() {
        *p = Some(path);
    }
}

/// Removes the inbox copy at `path`, if it is one (anything else is never touched).
pub fn discard_if_inbox<R: Runtime>(app: &AppHandle<R>, path: &str) {
    let Some(root) = inbox_root(app) else { return };
    let path = Path::new(path);
    if !is_inside(&root, path) || path == root {
        return;
    }
    // <root>/<id>/<name>: remove the id folder.
    if let Some(folder) = path.parent().filter(|f| *f != root && is_inside(&root, f)) {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// Launch sweep: nothing is importing yet, so every leftover is stale.
pub fn sweep<R: Runtime>(app: &AppHandle<R>) {
    if let Some(root) = inbox_root(app) {
        let _ = std::fs::remove_dir_all(root);
    }
}

fn bring_in(root: &Path, source: &Path) -> Result<PathBuf, String> {
    let name = source.file_name().and_then(|n| n.to_str()).unwrap_or("import");
    let folder = root.join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let dest = folder.join(safe_file_name(name));
    // iOS: our own Inbox copy is moved (same volume: cheap); otherwise copy and leave the
    // original alone (a Mac file belongs to the person).
    if cfg!(target_os = "ios") && is_app_inbox_file(source) && std::fs::rename(source, &dest).is_ok() {
        return Ok(dest);
    }
    std::fs::copy(source, &dest).map_err(|e| e.to_string())?;
    if cfg!(target_os = "ios") && is_app_inbox_file(source) {
        let _ = std::fs::remove_file(source);
    }
    Ok(dest)
}

/// Handles `RunEvent::Opened`: the first importable file URL wins. Other schemes (`skjald://`)
/// are not ours here.
pub fn handle_opened<R: Runtime>(app: &AppHandle<R>, urls: Vec<url::Url>) {
    let Some(source) = urls
        .iter()
        .filter(|u| u.scheme() == "file")
        .filter_map(|u| u.to_file_path().ok())
        .find(|p| p.file_name().and_then(|n| n.to_str()).map_or(false, accepts_file_name))
    else {
        if urls.iter().any(|u| u.scheme() == "file") {
            warn!("Opened a file Skjald cannot import; ignoring");
            let _ = app.emit("import-file-rejected", ());
        }
        return;
    };
    let Some(root) = inbox_root(app) else { return };
    let app = app.clone();
    // A recording can be gigabytes: never on the event loop.
    std::thread::spawn(move || match bring_in(&root, &source) {
        Ok(dest) => {
            info!("File opened from another app, ready to import");
            let path = dest.to_string_lossy().to_string();
            set_pending(path.clone());
            let _ = app.emit("import-file-opened", path);
        }
        Err(e) => {
            warn!("Could not take in the opened file: {e}");
            let _ = app.emit("import-file-rejected", ());
        }
    });
}

/// The file another app sent, once. The webview calls this on mount and on `import-file-opened`.
#[tauri::command]
pub fn import_take_pending_file() -> Option<String> {
    take_pending()
}

/// The sheet closed without importing: drop the inbox copy.
#[tauri::command]
pub fn import_discard_inbox_file<R: Runtime>(app: AppHandle<R>, path: String) {
    discard_if_inbox(&app, &path);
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

    #[test]
    fn pending_is_taken_once() {
        set_pending("/c/a.m4a".into());
        assert_eq!(take_pending().as_deref(), Some("/c/a.m4a"));
        assert_eq!(take_pending(), None);
    }

    #[test]
    fn bring_in_copies_and_keeps_the_original_off_ios() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("memo.m4a");
        std::fs::write(&src, b"abc").unwrap();
        let root = dir.path().join("import-inbox");
        let dest = bring_in(&root, &src).unwrap();
        assert!(is_inside(&root, &dest));
        assert_eq!(std::fs::read(&dest).unwrap(), b"abc");
        assert!(src.exists());
    }
}
