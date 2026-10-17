//! Live-recording controls that are not about audio capture itself: the language of the
//! meeting as it is being recorded, and whether there is room left to keep recording.
//!
//! * The in-meeting language (design handoff v5.1, "Language of this meeting") is a per-recording
//!   override of the global language preference. It is read by the live transcription worker for
//!   every new chunk, so it applies from the next chunk on and lines already transcribed keep
//!   the language they were read in. It never touches the saved preference, and it is cleared
//!   when a recording starts (every new recording begins on Auto-detect) and when the screen
//!   asks for Auto-detect. Retranscription and dictation do not read it.
//! * Parakeet has no language input (see `parakeet_provider`), so the override only changes
//!   what Whisper does; the command reports which engine is running so the UI can say so.

use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, Runtime};

static RECORDING_LANGUAGE: Mutex<Option<String>> = Mutex::new(None);

/// Languages the engine read this recording in, in the order first heard (at most `MAX_HEARD`), for
/// `meetings.transcription_language`. Cleared when a recording starts.
static HEARD_LANGUAGES: Mutex<Vec<String>> = Mutex::new(Vec::new());
const MAX_HEARD: usize = 3;

/// Notes the language a chunk was read in (a code such as "da"). Repeats and blanks are ignored.
pub fn note_heard_language(code: &str) {
    let code = code.trim().to_lowercase();
    if code.is_empty() {
        return;
    }
    if let Ok(mut heard) = HEARD_LANGUAGES.lock() {
        if !heard.contains(&code) && heard.len() < MAX_HEARD {
            heard.push(code);
        }
    }
}

/// What to store as the meeting's `transcription_language`: the codes heard, comma separated
/// ("da,en"), else the language the person chose for the meeting when it was a real one.
pub fn transcription_language_for_save() -> Option<String> {
    let heard = HEARD_LANGUAGES.lock().ok().map(|h| h.clone()).unwrap_or_default();
    language_record(&heard, recording_language().as_deref())
}

fn language_record(heard: &[String], chosen: Option<&str>) -> Option<String> {
    if !heard.is_empty() {
        return Some(heard.join(","));
    }
    chosen.filter(|c| !matches!(*c, "" | "auto" | "auto-translate")).map(str::to_string)
}

/// Language codes the in-meeting menu offers. Anything else is refused.
const ALLOWED: &[&str] = &["auto", "da", "en", "de"];

/// The language for the chunk about to be transcribed: the meeting's own choice if there is
/// one, else the global preference.
pub fn recording_language() -> Option<String> {
    let chosen = RECORDING_LANGUAGE.lock().ok().and_then(|l| l.clone());
    chosen.or_else(crate::get_language_preference_internal)
}

/// Back to Auto-detect for a new recording.
pub fn reset_recording_language() {
    if let Ok(mut l) = RECORDING_LANGUAGE.lock() {
        *l = None;
    }
    if let Ok(mut h) = HEARD_LANGUAGES.lock() {
        h.clear();
    }
}

/// Sets the language of the recording in progress (`None` is "auto"). "auto" here means
/// "follow whoever speaks": it overrides a global language or "auto-translate" too, because
/// the menu's choice is about this meeting only and is never translated.
#[tauri::command]
pub async fn set_recording_language(language: Option<String>) -> Result<(), String> {
    let language = language.unwrap_or_else(|| "auto".to_string());
    if !ALLOWED.contains(&language.as_str()) {
        return Err(format!("Unsupported meeting language: {language}"));
    }
    log::info!("Meeting language for this recording: {}", language);
    let mut slot = RECORDING_LANGUAGE.lock().map_err(|e| e.to_string())?;
    *slot = Some(language);
    Ok(())
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageStatus {
    /// Bytes free where recordings are written; `None` when the system would not say.
    pub free_bytes: Option<u64>,
}

#[cfg(unix)]
fn free_bytes_at(path: &std::path::Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `stat` is a zeroed out-parameter.
    if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

#[cfg(not(unix))]
fn free_bytes_at(path: &std::path::Path) -> Option<u64> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    disks
        .list()
        .iter()
        .filter(|d| path.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space())
}

fn recordings_dir<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    let app_data = app.path().app_data_dir().ok();
    let mut dir = crate::audio::recording_preferences::get_default_recordings_folder(app_data.as_deref());
    // The folder may not exist yet; ask about the nearest parent that does.
    while !dir.exists() {
        if !dir.pop() {
            break;
        }
    }
    dir
}

/// Free space where recordings are kept, for the "Storage almost full" notice.
#[tauri::command]
pub async fn recording_storage_status<R: Runtime>(app: AppHandle<R>) -> Result<StorageStatus, String> {
    Ok(StorageStatus { free_bytes: free_bytes_at(&recordings_dir(&app)) })
}


#[cfg(test)]
mod heard_language_tests {
    use super::*;

    #[test]
    fn the_codes_heard_win_over_the_chosen_language() {
        assert_eq!(language_record(&["da".into(), "en".into()], Some("de")).as_deref(), Some("da,en"));
    }

    #[test]
    fn with_nothing_heard_only_a_real_choice_is_stored() {
        assert_eq!(language_record(&[], Some("da")).as_deref(), Some("da"));
        assert_eq!(language_record(&[], Some("auto")), None);
        assert_eq!(language_record(&[], Some("auto-translate")), None);
        assert_eq!(language_record(&[], None), None);
    }
}
