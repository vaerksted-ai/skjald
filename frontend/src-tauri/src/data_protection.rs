//! iOS Data Protection for what Skjald stores: the database (and its -wal / -shm), the meeting and
//! recording folders, `metadata.json`, checkpoints.
//!
//! The class is `completeUntilFirstUserAuthentication`: the files are encrypted with a key that is
//! unavailable until the first unlock after boot, and stays available while the phone is locked
//! afterwards. `complete` would be wrong, because a recording has to keep writing with the screen
//! locked. iOS gives new app files this class by default; this module sets it explicitly on what is
//! already there, and reads it back, so "encrypted at rest" can be claimed from a check instead of an
//! assumption (`privacy::record::at_rest_claim`). Models are skipped: large and not sensitive.
//!
//! Never fails the app: every error is logged and reported as "not verified". Other platforms:
//! nothing to do (Mac: FileVault, see `privacy::record`).

use tauri::AppHandle;

/// Directory names left alone when walking: the downloaded models.
pub const SKIP_DIRS: &[&str] = &["models"];

/// What the plugin counted. Pure, so the rule is testable without a device.
pub fn verified(total: u64, failed: u64, mismatched: u64) -> bool {
    total > 0 && failed == 0 && mismatched == 0
}

/// `(passcode_set, data_protection_verified)`. Both `None` off iOS. On iOS the protection pass is
/// re-run (idempotent), so the answer is what the files carry now.
#[cfg(target_os = "ios")]
pub async fn probe(app: &AppHandle) -> (Option<bool>, Option<bool>) {
    let app = app.clone();
    tokio::task::spawn_blocking(move || {
        let passcode = passcode_set(&app);
        let verified = protect(&app);
        (passcode, verified)
    })
    .await
    .unwrap_or((None, None))
}

#[cfg(not(target_os = "ios"))]
pub async fn probe(_app: &AppHandle) -> (Option<bool>, Option<bool>) {
    (None, None)
}

/// Applies the protection class in the background at launch.
#[cfg(target_os = "ios")]
pub fn start(app: &AppHandle) {
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("data-protection".into()).spawn(move || {
        protect(&app);
    });
    if let Err(e) = spawned {
        log::error!("data-protection: could not start: {}", e);
    }
}

#[cfg(not(target_os = "ios"))]
pub fn start(_app: &AppHandle) {}

#[cfg(target_os = "ios")]
fn roots(app: &AppHandle) -> Vec<String> {
    use tauri::Manager;
    let mut roots = Vec::new();
    let app_data = app.path().app_data_dir().ok();
    if let Some(dir) = &app_data {
        roots.push(dir.clone());
    }
    // The recordings folder is normally inside the app data directory; walk it separately only if not.
    let recordings = crate::audio::recording_preferences::get_default_recordings_folder(app_data.as_deref());
    if !roots.iter().any(|r| recordings.starts_with(r)) {
        roots.push(recordings);
    }
    roots.into_iter().map(|p| p.to_string_lossy().to_string()).collect()
}

#[cfg(target_os = "ios")]
fn protect(app: &AppHandle) -> Option<bool> {
    use tauri_plugin_recording_session::RecordingSessionExt;
    let skip = SKIP_DIRS.iter().map(|s| s.to_string()).collect();
    match app.recording_session().protect_data(roots(app), skip) {
        Ok(r) => {
            log::info!(
                "data-protection: {} items, {} changed, {} failed, {} not read back as set",
                r.total, r.changed, r.failed, r.mismatched
            );
            Some(verified(r.total, r.failed, r.mismatched))
        }
        Err(e) => {
            log::error!("data-protection: {}", e);
            None
        }
    }
}

#[cfg(target_os = "ios")]
fn passcode_set(app: &AppHandle) -> Option<bool> {
    use tauri_plugin_recording_session::RecordingSessionExt;
    match app.recording_session().passcode_set() {
        Ok(v) => v,
        Err(e) => {
            log::error!("data-protection: passcode check: {}", e);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_needs_something_checked_and_nothing_wrong() {
        assert!(verified(120, 0, 0));
        assert!(!verified(0, 0, 0), "nothing walked proves nothing");
        assert!(!verified(120, 1, 0));
        assert!(!verified(120, 0, 3), "a Simulator reads nothing back");
    }
}
