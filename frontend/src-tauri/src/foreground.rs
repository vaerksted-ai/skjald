//! Work that needs the GPU cannot run while the app is in the background on iOS (Metal refuses
//! it). Such work waits for the app to come back instead of failing; see
//! `notifications::outcome_ready` for the flag the webview keeps.

use crate::notifications::outcome_ready::{foreground_epoch, is_foreground};
use log::info;
use std::sync::atomic::{AtomicBool, Ordering};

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
            info!("{} is waiting for the app to come to the front (the GPU is not available in the background)", what);
            logged = true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}
