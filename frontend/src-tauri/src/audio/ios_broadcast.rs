//! Other apps' audio on iOS: the "system" stream of a recording, fed by the ReplayKit broadcast
//! extension (docs/IOS_SYSTEM_AUDIO.md).
//!
//! The extension writes 16 kHz mono PCM to a ring file in the App Group container; this module
//! reads it (`skjald_core::recording::broadcast_ring`) and hands the samples to the same
//! `AudioCapture` every other system stream uses, as `DeviceType::System`, so the pipeline's
//! mixing, ducking, VAD and the mic-only/system-only diarization sinks need no change.
//!
//! The command surface compiles everywhere and answers "unsupported" off iOS (like
//! `storekit.rs`), so the webview can call it unconditionally.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use log::{info, warn};
use serde::Serialize;
use skjald_core::recording::broadcast_ring::{self, CaptureGate, Poll, RingReader, SAMPLE_RATE};
use tokio::sync::mpsc;

use super::devices::{AudioDevice, DeviceType as DeviceKind};
use super::pipeline::AudioCapture;
use super::recording_state::{AudioChunk, DeviceType, RecordingState};

/// The ring file, once the plugin has said the build can capture other apps' audio.
static RING_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Whether the recording may take call audio onto disk right now: true only past consent (no
/// persistence hold, or the hold released) and while a recording runs. It decides whether the
/// capture gate (broadcast_ring.rs) is stamped; with the gate closed the extension writes nothing.
static CAPTURE_ALLOWED: AtomicBool = AtomicBool::new(false);

/// The recording's start sets this to "no hold armed"; releasing the hold sets it true; discarding
/// the held take, or stopping, sets it false. Safe to call on every platform (it only sets a flag).
pub fn allow_capture(allowed: bool) {
    CAPTURE_ALLOWED.store(allowed, Ordering::SeqCst);
    if !allowed {
        // Close at once rather than waiting for the stamp to go stale.
        if let Some(path) = RING_PATH.get() {
            CaptureGate::new(broadcast_ring::gate_path_for(path)).close();
        }
    }
}

/// Name of the pseudo-device that stands for the broadcast in the recording pipeline.
pub const DEVICE_NAME: &str = "Call audio (broadcast)";

/// How often the ring is read. Ten times a second is 1600 samples a read.
const POLL_EVERY: Duration = Duration::from_millis(100);
/// When the stream is this far behind the clock the gap is filled with silence (the other app
/// plays nothing, or no broadcast is running), so the mixer keeps getting aligned windows from
/// both streams and the mic path never waits on a stream that has nothing to say.
/// The gate is re-stamped this often; the extension treats one older than 5 s as closed.
const GATE_REFRESH: Duration = Duration::from_secs(1);
const PAD_AFTER_SAMPLES: i64 = (SAMPLE_RATE as i64) / 2;

/// Called once at startup, on iOS only, with the plugin's `ringPath`.
pub fn configure(path: PathBuf) {
    let _ = RING_PATH.set(path);
}

/// True when this build can capture other apps' audio.
pub fn supported() -> bool {
    RING_PATH.get().is_some()
}

/// The pseudo-device `resolve_system_or_default` hands the recording on iOS, or `None` in a build
/// without the extension (recording is then mic-only, as before).
pub fn system_device() -> Option<Arc<AudioDevice>> {
    supported().then(|| Arc::new(AudioDevice::new(DEVICE_NAME.to_string(), DeviceKind::Output)))
}

/// Reads the ring for as long as the recording runs.
pub struct BroadcastStream {
    task: tokio::task::JoinHandle<()>,
}

impl BroadcastStream {
    pub fn start(
        device: Arc<AudioDevice>,
        state: Arc<RecordingState>,
        recording_sender: Option<mpsc::UnboundedSender<AudioChunk>>,
    ) -> anyhow::Result<Self> {
        let path = RING_PATH
            .get()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("call audio is not available in this build"))?;
        // 16 kHz mono: `AudioCapture` resamples to the pipeline's 48 kHz itself.
        let capture = AudioCapture::new(device, state, SAMPLE_RATE, 1, DeviceType::System, recording_sender);

        let gate = CaptureGate::new(broadcast_ring::gate_path_for(&path));
        let task = tokio::spawn(async move {
            let started = Instant::now();
            let mut last_stamp: Option<Instant> = None;
            let mut emitted: i64 = 0;
            let mut reader: Option<RingReader> = None;
            let mut was_live = false;
            let mut tick = tokio::time::interval(POLL_EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

            loop {
                tick.tick().await;

                // The capture gate: stamped about once a second while capture is allowed, so a
                // crash of the app closes it within seconds; removed the moment it is not.
                if CAPTURE_ALLOWED.load(Ordering::SeqCst) {
                    if last_stamp.map_or(true, |t| t.elapsed() >= GATE_REFRESH) {
                        if let Err(e) = gate.stamp(broadcast_ring::now_ms()) {
                            warn!("call audio: cannot open the capture gate: {}", e);
                        }
                        last_stamp = Some(Instant::now());
                    }
                } else if last_stamp.take().is_some() {
                    gate.close();
                }

                if reader.is_none() {
                    // The file appears with the first broadcast of this install.
                    reader = RingReader::open(&path).unwrap_or_else(|e| {
                        warn!("call audio: cannot open the ring: {}", e);
                        None
                    });
                }

                let mut real: Vec<f32> = Vec::new();
                if let Some(r) = reader.as_mut() {
                    match r.poll() {
                        Ok(Poll::Samples { samples, lost }) => {
                            if lost > 0 {
                                warn!("call audio: {} samples were overwritten before they were read", lost);
                            }
                            real = samples;
                        }
                        Ok(Poll::Idle) => {}
                        Err(e) => warn!("call audio: ring read failed: {}", e),
                    }
                    let live = r.header().ok().flatten().map(|h| h.is_live(broadcast_ring::now_ms())).unwrap_or(false);
                    if live != was_live {
                        info!("call audio: broadcast {}", if live { "started" } else { "ended" });
                        was_live = live;
                    }
                }

                if !real.is_empty() {
                    emitted += real.len() as i64;
                    capture.process_audio_data(&real);
                }

                // Pace by the clock: the stream should have produced `elapsed * 16000` samples by
                // now. When it is more than half a second short, fill the shortfall with silence.
                let due = (started.elapsed().as_secs_f64() * SAMPLE_RATE as f64) as i64;
                let short = due - emitted;
                if short > PAD_AFTER_SAMPLES {
                    capture.process_audio_data(&vec![0.0f32; short as usize]);
                    emitted += short;
                }
            }
        });

        info!("call audio: reading the broadcast ring");
        Ok(Self { task })
    }

    /// Stops reading and asks the extension to end the broadcast, so the system's red recording
    /// indicator does not outlive the meeting.
    pub fn stop(self) {
        self.task.abort();
        allow_capture(false);
        request_stop();
    }
}

/// Closes the capture gate, sets the ring's stop flag (the extension checks it on every buffer and finishes), then, a
/// moment later, overwrites what the ring still holds: up to a minute of other people's voices
/// in plain PCM must not outlive the meeting it was captured for.
pub fn request_stop() {
    let Some(path) = RING_PATH.get().cloned() else { return };
    CaptureGate::new(broadcast_ring::gate_path_for(&path)).close();
    if let Ok(Some(reader)) = RingReader::open(&path) {
        if let Err(e) = reader.request_stop() {
            warn!("call audio: could not ask the broadcast to stop: {}", e);
        }
    }
    std::thread::spawn(move || {
        // The extension needs a buffer or two to see the flag and stop writing.
        std::thread::sleep(Duration::from_millis(1500));
        scrub_at(&path);
    });
}

fn scrub_at(path: &std::path::Path) {
    if let Ok(Some(reader)) = RingReader::open(path) {
        if let Err(e) = reader.scrub() {
            warn!("call audio: could not clear the audio file: {}", e);
        }
    }
}

/// What the webview shows.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CallAudioStatus {
    /// This build has the extension and the App Group. False: hide the control.
    pub supported: bool,
    /// `unsupported` | `off` (no broadcast) | `live` (call audio is flowing in) | `ended`.
    pub state: &'static str,
}

pub fn status_now() -> CallAudioStatus {
    let Some(path) = RING_PATH.get() else {
        return CallAudioStatus { supported: false, state: "unsupported" };
    };
    let state = match RingReader::open(path) {
        Ok(Some(r)) => match r.header() {
            Ok(Some(h)) if h.is_live(broadcast_ring::now_ms()) => "live",
            Ok(Some(h)) if h.state == broadcast_ring::BroadcastState::Stopped => "ended",
            _ => "off",
        },
        _ => "off",
    };
    CallAudioStatus { supported: true, state }
}

/// Resolves the plugin's answer at startup. iOS only.
#[cfg(target_os = "ios")]
pub fn init<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri_plugin_recording_session::RecordingSessionExt;
    match app.recording_session().broadcast_info() {
        Ok(info) if info.available => {
            if let Some(path) = info.ring_path {
                info!("call audio: available, ring at {}", path);
                let path = PathBuf::from(path);
                // Whatever an earlier run left (a crash, a force quit) goes now, gate included.
                CaptureGate::new(broadcast_ring::gate_path_for(&path)).close();
                scrub_at(&path);
                configure(path);
            }
        }
        Ok(_) => info!("call audio: not in this build (no broadcast extension or App Group)"),
        Err(e) => warn!("call audio: the plugin did not answer: {}", e),
    }
}

/// `{ supported, state }`. Always callable; off iOS it is `{ supported: false }`.
#[tauri::command]
pub async fn call_audio_status() -> CallAudioStatus {
    tauri::async_runtime::spawn_blocking(status_now)
        .await
        .unwrap_or(CallAudioStatus { supported: false, state: "unsupported" })
}

/// Shows the system's "Start Broadcast" sheet. The person still has to tap Start Broadcast.
#[tauri::command]
pub async fn call_audio_start_broadcast<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        if !supported() {
            return Err("Call audio is not available in this build".into());
        }
        return tauri::async_runtime::spawn_blocking(move || {
            app.recording_session().broadcast_present_picker().map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Err("Call audio capture is an iOS feature".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_follows_the_allowed_flag_not_the_stream() {
        // The flag is process-global: this test only reads what allow_capture does to it.
        allow_capture(false);
        assert!(!CAPTURE_ALLOWED.load(Ordering::SeqCst));
        allow_capture(true);
        assert!(CAPTURE_ALLOWED.load(Ordering::SeqCst));
        allow_capture(false);
    }

    #[test]
    fn unsupported_until_configured() {
        // RING_PATH is process-global, so this test only checks the unconfigured answer when
        // no other test in this binary configures it.
        if !supported() {
            assert_eq!(status_now(), CallAudioStatus { supported: false, state: "unsupported" });
            assert!(system_device().is_none());
        }
    }
}
