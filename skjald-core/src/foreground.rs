//! Work that needs the GPU cannot run while the app is in the background on iOS (Metal refuses
//! it). Such work waits for the app to come back instead of failing.
//!
//! The host reports whether the app is in front: the Tauri app from the webview's page visibility
//! (`set_app_foreground`), the SwiftUI app from the scene phase (`cloud_set_app_foreground`).
//! Unreported, the app counts as in front.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Whether the app is in front.
static APP_FOREGROUND: AtomicBool = AtomicBool::new(true);

/// Counts the times the app came to the front, so a waiter can tell "in front again" from
/// "the flag was never lowered".
static FOREGROUND_EPOCH: AtomicU64 = AtomicU64::new(0);

pub fn set_foreground(foreground: bool) {
    if foreground && !APP_FOREGROUND.swap(true, Ordering::SeqCst) {
        FOREGROUND_EPOCH.fetch_add(1, Ordering::SeqCst);
    } else if !foreground {
        APP_FOREGROUND.store(false, Ordering::SeqCst);
    }
}

pub fn foreground_epoch() -> u64 {
    FOREGROUND_EPOCH.load(Ordering::SeqCst)
}

pub fn is_foreground() -> bool {
    APP_FOREGROUND.load(Ordering::SeqCst)
}

/// whisper_full's "failed to encode" (-6): what a Metal command buffer refused in the
/// background looks like by the time it reaches us.
pub fn is_gpu_refusal(error: &str) -> bool {
    cfg!(target_os = "ios") && error.contains("Error code: -6")
}

/// Returns once the app is in front, or at once if `abort` is set. `after` is the foreground
/// epoch to wait past; `None` waits only while the flag says background. `what` names the work
/// in the log.
pub async fn wait_for_foreground(abort: &AtomicBool, after: Option<u64>) {
    wait_for_foreground_named(abort, after, "Work").await
}

pub async fn wait_for_foreground_named(abort: &AtomicBool, after: Option<u64>, what: &str) {
    let mut logged = false;
    loop {
        let ready = match after {
            Some(epoch) => foreground_epoch() > epoch && is_foreground(),
            None => is_foreground(),
        };
        if ready || abort.load(Ordering::SeqCst) {
            return;
        }
        if !logged {
            log::info!("{} is waiting for the app to come to the front (the GPU is not available in the background)", what);
            logged = true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}
