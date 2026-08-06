//! Cross-platform modifier-only push-to-talk / hands-free dictation trigger.
//!
//! `tauri-plugin-global-shortcut` (and the Win32/Carbon APIs it wraps) can only register
//! a *modifier + real key* combo - it cannot use a bare modifier (Ctrl+Win) or the Fn key
//! as a trigger at all. This module replaces it with a low-level, always-passthrough key
//! listener per platform (`windows.rs` / `macos.rs`) feeding a small state machine that
//! recognizes two configurable chords: `hold` (press-and-hold to dictate) and `handsfree`
//! (`hold` + Space, latches listening on so the user can take their hands off the keyboard).
//!
//! Privacy note: the listeners only ever classify and forward a fixed six-token vocabulary
//! (`Control`, `Alt`, `Shift`, `Super`, `Fn`, `Space`) - regular typing (letters, digits,
//! everything else) is never inspected or forwarded, in either normal or rebind-capture
//! mode. This keeps the rebind UI to "which modifiers + Space" (matching the two-stage
//! Ctrl+Win / Fn design) without turning the underlying system-wide hook into a keylogger.

#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
#[path = "stub.rs"]
mod platform;

use std::collections::HashSet;
use std::sync::Mutex;

use log::{info, warn};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};
#[cfg(not(target_os = "ios"))]
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{sleep, Duration, Instant};

use super::preferences::{self, KeyChord};
use super::{commands, hud};

/// Modifier tokens that may make up a `hold` chord. `Space` is deliberately the only
/// non-modifier token the listeners ever report, so a `handsfree` chord is always
/// exactly `hold` plus `Space` - see the module doc comment for why.
pub const MODIFIER_TOKENS: &[&str] = &["Control", "Alt", "Shift", "Super", "Fn"];
pub const EXTRA_TOKEN: &str = "Space";

#[derive(Debug, Clone)]
pub struct RawKeyEvent {
    pub token: String,
    pub pressed: bool,
    /// When the platform listener observed this event (`std::time::Instant::now()` at the
    /// OS callback), so the dispatcher can log how long the event sat in the channel before
    /// being processed - distinguishes OS/hook delivery delay from dispatcher scheduling delay.
    pub sent_at: std::time::Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Native,
    Fallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionStatus {
    Granted,
    Denied,
    NotDetermined,
    NotApplicable,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackendStatus {
    pub backend: Backend,
    pub permission: PermissionStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureTarget {
    Hold,
    HandsFree,
}

enum ControlMsg {
    UpdateChords(KeyChord, KeyChord),
    StartCapture(CaptureTarget, oneshot::Sender<()>),
    FinishCapture(bool, oneshot::Sender<Option<KeyChord>>),
}

struct NativeHotkeyHandle {
    control_tx: mpsc::UnboundedSender<ControlMsg>,
}

static HANDLE: Mutex<Option<NativeHotkeyHandle>> = Mutex::new(None);
static STATUS: Mutex<BackendStatus> = Mutex::new(BackendStatus {
    backend: Backend::Fallback,
    permission: PermissionStatus::NotApplicable,
});

/// Install the native listener, falling back to the legacy accelerator-based push-to-talk
/// shortcut if the platform listener can't be started (permission denied, hook install
/// failure, or an unsupported platform). Safe to call again later via `retry`.
pub fn install<R: Runtime>(app: &AppHandle<R>) {
    let prefs = preferences::load_dictation_preferences(app);

    match platform::spawn_listener() {
        Ok(key_rx) => {
            // Native is taking over dispatch; make sure no stale fallback accelerator
            // is still registered and could double-fire alongside it.
            #[cfg(not(target_os = "ios"))]
            let _ = app.global_shortcut().unregister_all();

            let (control_tx, control_rx) = mpsc::unbounded_channel();
            *HANDLE.lock().unwrap() = Some(NativeHotkeyHandle { control_tx });
            *STATUS.lock().unwrap() = BackendStatus {
                backend: Backend::Native,
                permission: platform::permission_status(),
            };

            let app_clone = app.clone();
            tauri::async_runtime::spawn(run_dispatcher(
                app_clone,
                key_rx,
                control_rx,
                prefs.hold_shortcut,
                prefs.handsfree_shortcut,
            ));
            info!("Dictation: native modifier-only listener installed");
        }
        Err(e) => {
            warn!(
                "Dictation: native listener unavailable ({}), using fallback shortcut '{}'",
                e, prefs.fallback_shortcut
            );
            *HANDLE.lock().unwrap() = None;
            *STATUS.lock().unwrap() = BackendStatus {
                backend: Backend::Fallback,
                permission: platform::permission_status(),
            };
            if let Err(e) = super::register_shortcut(app, &prefs.fallback_shortcut) {
                warn!("Dictation: failed to register fallback shortcut: {}", e);
            }
        }
    }
}

/// Re-attempt installing the native listener if it isn't already active (e.g. after the
/// user grants the macOS Input Monitoring permission). No-op if native is already active.
pub fn retry<R: Runtime>(app: &AppHandle<R>) -> BackendStatus {
    if HANDLE.lock().unwrap().is_none() {
        install(app);
    }
    status()
}

pub fn status() -> BackendStatus {
    STATUS.lock().unwrap().clone()
}

/// Push newly-saved chords into the running dispatcher (no-op if native isn't active).
pub fn update_chords(hold: KeyChord, handsfree: KeyChord) {
    if let Some(h) = HANDLE.lock().unwrap().as_ref() {
        let _ = h.control_tx.send(ControlMsg::UpdateChords(hold, handsfree));
    }
}

pub async fn start_capture(target: CaptureTarget) -> Result<(), String> {
    let tx = control_sender()?;
    let (ack_tx, ack_rx) = oneshot::channel();
    tx.send(ControlMsg::StartCapture(target, ack_tx))
        .map_err(|_| "Native dictation listener is not active".to_string())?;
    ack_rx
        .await
        .map_err(|_| "Native dictation listener stopped responding".to_string())
}

pub async fn finish_capture(commit: bool) -> Result<Option<KeyChord>, String> {
    let tx = control_sender()?;
    let (reply_tx, reply_rx) = oneshot::channel();
    tx.send(ControlMsg::FinishCapture(commit, reply_tx))
        .map_err(|_| "Native dictation listener is not active".to_string())?;
    reply_rx
        .await
        .map_err(|_| "Native dictation listener stopped responding".to_string())
}

fn control_sender() -> Result<mpsc::UnboundedSender<ControlMsg>, String> {
    HANDLE
        .lock()
        .unwrap()
        .as_ref()
        .map(|h| h.control_tx.clone())
        .ok_or_else(|| "Native dictation listener is not active".to_string())
}

fn as_set(chord: &KeyChord) -> HashSet<String> {
    chord.keys.iter().cloned().collect()
}

fn as_chord(set: &HashSet<String>) -> KeyChord {
    let mut keys: Vec<String> = set.iter().cloned().collect();
    keys.sort();
    KeyChord { keys }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Idle,
    Guarding,
    HoldListening,
    HandsFreeListening,
}

struct CaptureState {
    held: HashSet<String>,
    peak: HashSet<String>,
    last_finalized: Option<HashSet<String>>,
}

async fn run_dispatcher<R: Runtime>(
    app: AppHandle<R>,
    mut key_rx: mpsc::UnboundedReceiver<RawKeyEvent>,
    mut control_rx: mpsc::UnboundedReceiver<ControlMsg>,
    initial_hold: KeyChord,
    initial_handsfree: KeyChord,
) {
    let mut hold_chord = as_set(&initial_hold);
    let mut handsfree_chord = as_set(&initial_handsfree);
    let mut held: HashSet<String> = HashSet::new();
    let mut mode = Mode::Idle;
    let mut disengaged_since_latch = false;
    let mut capture: Option<CaptureState> = None;

    // A guard timer that can be armed/disarmed repeatedly without allocating a new
    // future each time - see tokio's `Sleep::reset` docs for this pattern.
    let guard_sleep = sleep(Duration::from_secs(3600));
    tokio::pin!(guard_sleep);
    let mut guard_active = false;

    // Debounces capture finalization: `held` briefly bounces through empty mid-gesture
    // both from ordinary human key timing and, notably, because Windows injects a
    // synthetic Ctrl press+release around every physical Windows-key press (a legacy
    // compatibility shim so Ctrl+Esc-only software still opens the Start Menu). Without
    // this, a two-key capture like Ctrl+Win finalizes on whichever key's release happens
    // to make `held` empty first, instead of the whole chord.
    let capture_settle = sleep(Duration::from_secs(3600));
    tokio::pin!(capture_settle);
    let mut capture_settle_active = false;

    loop {
        tokio::select! {
            biased;

            maybe_msg = control_rx.recv() => {
                match maybe_msg {
                    Some(ControlMsg::UpdateChords(hold, handsfree)) => {
                        hold_chord = as_set(&hold);
                        handsfree_chord = as_set(&handsfree);
                    }
                    Some(ControlMsg::StartCapture(target, ack)) => {
                        info!("Dictation: capture started for {:?}", target);
                        capture = Some(CaptureState {
                            held: HashSet::new(),
                            peak: HashSet::new(),
                            last_finalized: None,
                        });
                        mode = Mode::Idle;
                        guard_active = false;
                        capture_settle_active = false;
                        held.clear();
                        let _ = ack.send(());
                    }
                    Some(ControlMsg::FinishCapture(commit, reply)) => {
                        let result = if commit {
                            capture.as_ref().and_then(|c| c.last_finalized.clone())
                        } else {
                            None
                        };
                        info!("Dictation: capture finished, commit={} result={:?}", commit, result);
                        capture = None;
                        capture_settle_active = false;
                        held.clear();
                        let _ = reply.send(result.map(|set| as_chord(&set)));
                    }
                    None => break,
                }
            }

            maybe_event = key_rx.recv() => {
                let Some(event) = maybe_event else { break };
                info!(
                    "Dictation: raw key event token={} pressed={} delay_ms={}",
                    event.token,
                    event.pressed,
                    event.sent_at.elapsed().as_millis()
                );

                if event.pressed {
                    held.insert(event.token.clone());
                } else {
                    held.remove(&event.token);
                }

                if let Some(cap) = capture.as_mut() {
                    cap.held = held.clone();
                    for k in &held {
                        cap.peak.insert(k.clone());
                    }
                    if held.is_empty() {
                        if !cap.peak.is_empty() {
                            // Don't finalize the instant everything releases: arm a short
                            // settle timer instead, so a new key arriving within it (e.g.
                            // the real Super press right after a phantom Ctrl blip) keeps
                            // accumulating into the same chord rather than starting over.
                            capture_settle
                                .as_mut()
                                .reset(Instant::now() + Duration::from_millis(200));
                            capture_settle_active = true;
                            let chord = as_chord(&cap.peak);
                            let _ = app.emit(
                                "dictation-capture-update",
                                serde_json::json!({ "keys": chord.keys, "finalized": false }),
                            );
                        }
                    } else {
                        capture_settle_active = false;
                        let chord = as_chord(&held);
                        let _ = app.emit(
                            "dictation-capture-update",
                            serde_json::json!({ "keys": chord.keys, "finalized": false }),
                        );
                    }
                    continue;
                }

                match mode {
                    Mode::Idle => {
                        if held == hold_chord {
                            mode = Mode::Guarding;
                            guard_sleep.as_mut().reset(Instant::now() + Duration::from_millis(150));
                            guard_active = true;
                        }
                    }
                    Mode::Guarding => {
                        if held == handsfree_chord {
                            guard_active = false;
                            mode = Mode::HandsFreeListening;
                            disengaged_since_latch = false;
                            spawn_pressed(&app);
                            hud::show_listening_handsfree(&app);
                        } else if held != hold_chord {
                            // Either an unrelated key joined (e.g. Ctrl+Win+D, an OS
                            // shortcut) or a hold key was released early - don't fire.
                            guard_active = false;
                            mode = Mode::Idle;
                        }
                    }
                    Mode::HoldListening => {
                        if held == handsfree_chord {
                            mode = Mode::HandsFreeListening;
                            disengaged_since_latch = false;
                            hud::show_listening_handsfree(&app);
                        } else if !held.is_superset(&hold_chord) {
                            mode = Mode::Idle;
                            spawn_released(&app);
                        }
                    }
                    Mode::HandsFreeListening => {
                        if held.is_empty() {
                            disengaged_since_latch = true;
                        } else if disengaged_since_latch
                            && event.pressed
                            && (held == hold_chord || held == handsfree_chord)
                        {
                            mode = Mode::Idle;
                            disengaged_since_latch = false;
                            spawn_released(&app);
                        }
                    }
                }
            }

            () = &mut guard_sleep, if guard_active => {
                guard_active = false;
                if mode == Mode::Guarding && held == hold_chord {
                    mode = Mode::HoldListening;
                    spawn_pressed(&app);
                }
            }

            () = &mut capture_settle, if capture_settle_active => {
                capture_settle_active = false;
                if let Some(cap) = capture.as_mut() {
                    if !cap.peak.is_empty() {
                        cap.last_finalized = Some(cap.peak.clone());
                        let chord = as_chord(&cap.peak);
                        info!("Dictation: capture settled, finalizing on {:?}", chord.keys);
                        let _ = app.emit(
                            "dictation-capture-update",
                            serde_json::json!({ "keys": chord.keys, "finalized": true }),
                        );
                        cap.peak.clear();
                    }
                }
            }
        }
    }

    *HANDLE.lock().unwrap() = None;
    *STATUS.lock().unwrap() = BackendStatus {
        backend: Backend::Fallback,
        permission: platform::permission_status(),
    };
    warn!("Dictation: native listener dispatcher stopped");
}

fn spawn_pressed<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        commands::on_hotkey_pressed(app).await;
    });
}

fn spawn_released<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        commands::on_hotkey_released(app).await;
    });
}
