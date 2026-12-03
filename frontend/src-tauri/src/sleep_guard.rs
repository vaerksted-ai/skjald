//! Stops a recording that kept "running" through a sleep.
//!
//! Close the lid after a meeting without pressing Stop and the Mac sleeps with the recording still open. On waking, the
//! recording is hours old (one run came back 1077 minutes long, with seventeen "speakers"), and the audio after the
//! meeting is silence. The audio device is gone while the Mac sleeps, so there is nothing to keep: when the Mac wakes
//! and a recording was running, the webview is told and finishes it like a Stop.
//!
//! A sleep is seen as a jump: the wall clock moves on while a clock that does not tick during sleep does not
//! (`CLOCK_UPTIME_RAW` on macOS, `CLOCK_MONOTONIC` on Linux). A gap this long is not a busy machine: the check runs
//! every few seconds. No notification API and no extra permission is needed. Windows has no such clock here yet.

use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Runtime};

/// How often the clocks are compared.
const TICK: Duration = Duration::from_secs(5);
/// A gap at least this long between the two clocks is a sleep (a busy tick is seconds, a lid is minutes).
const SLEPT_AFTER: Duration = Duration::from_secs(45);

/// Seconds the machine has been awake (not asleep), or `None` where there is no such clock.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn awake_seconds() -> Option<f64> {
    #[cfg(target_os = "macos")]
    const CLOCK: libc::clockid_t = libc::CLOCK_UPTIME_RAW;
    #[cfg(target_os = "linux")]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `ts` is a valid, writable timespec for the call.
    let ok = unsafe { libc::clock_gettime(CLOCK, &mut ts) } == 0;
    ok.then(|| ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn awake_seconds() -> Option<f64> {
    None
}

fn wall_seconds() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// How long the machine slept between two readings of the clocks: the wall clock's step minus the awake clock's.
/// Negative steps (the clock set backwards) and small ones are not a sleep.
pub fn slept_between(wall_before: f64, wall_after: f64, awake_before: f64, awake_after: f64) -> Option<Duration> {
    let gap = (wall_after - wall_before) - (awake_after - awake_before);
    (gap >= SLEPT_AFTER.as_secs_f64()).then(|| Duration::from_secs_f64(gap))
}

/// Watches for sleeps for as long as the app runs, and says so when one happened during a recording.
pub fn start<R: Runtime>(app: AppHandle<R>) {
    if awake_seconds().is_none() {
        return;
    }
    std::thread::Builder::new()
        .name("sleep-guard".into())
        .spawn(move || {
            let (mut wall, mut awake) = (wall_seconds(), awake_seconds().unwrap_or(0.0));
            loop {
                std::thread::sleep(TICK);
                let (wall_now, awake_now) = (wall_seconds(), awake_seconds().unwrap_or(awake));
                if let Some(slept) = slept_between(wall, wall_now, awake, awake_now) {
                    if crate::audio::recording_commands::recording_is_live() {
                        log::warn!(
                            "The Mac slept for {} s while a recording was open: telling the app to stop it",
                            slept.as_secs()
                        );
                        let _ = app.emit("recording-slept", serde_json::json!({ "sleptSeconds": slept.as_secs() }));
                    }
                }
                (wall, awake) = (wall_now, awake_now);
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lid_closed_for_an_hour_is_a_sleep() {
        // Five seconds awake, then an hour asleep, then five seconds: the wall clock moved 3610 s, the awake clock 10 s.
        let gap = slept_between(1_000.0, 4_610.0, 500.0, 510.0).expect("a sleep");
        assert_eq!(gap.as_secs(), 3_600);
    }

    #[test]
    fn a_busy_tick_or_a_clock_set_back_is_not() {
        assert!(slept_between(0.0, 5.0, 0.0, 5.0).is_none());
        assert!(slept_between(0.0, 12.0, 0.0, 5.0).is_none(), "seven seconds of drift is not a lid");
        assert!(slept_between(100.0, 40.0, 0.0, 5.0).is_none(), "the clock was set backwards");
    }
}
