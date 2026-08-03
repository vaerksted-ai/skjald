//! Windows backend for the native modifier-only hotkey listener.
//!
//! Installs a `WH_KEYBOARD_LL` low-level global keyboard hook on a dedicated thread
//! with its own Win32 message loop (required for low-level hooks to receive callbacks).
//! The hook proc only ever classifies and forwards events - it always calls
//! `CallNextHookEx` so normal typing and other apps'/the OS's own shortcuts are never
//! blocked or swallowed.
//!
//! `WH_KEYBOARD_LL` is a discrete press/release event stream, and under system load (or
//! when another low-level hook earlier in the chain doesn't call `CallNextHookEx`) it can
//! occasionally drop an event - most commonly a key-up. A dropped key-up leaves that
//! token stuck "held" forever from the dispatcher's point of view, which permanently
//! wedges an in-progress shortcut capture (or a hold/hands-free dictation session that
//! never releases). `spawn_reconciler` below polls `GetAsyncKeyState` as a ground-truth
//! backstop and synthesizes the missing transition whenever the event stream and the
//! physical key state disagree.

use std::sync::mpsc as std_mpsc;
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::mpsc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN,
    VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage,
    HC_ACTION, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

use super::{PermissionStatus, RawKeyEvent};

static KEY_SENDER: Mutex<Option<mpsc::UnboundedSender<RawKeyEvent>>> = Mutex::new(None);

/// Tokens the hook proc and the reconciliation poll both currently believe are held,
/// mirroring whatever has actually been sent down `KEY_SENDER` so either source can
/// tell whether a press/release is a real state change worth forwarding.
static HELD_TOKENS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Every token the listener tracks, paired with all the virtual keys that count as
/// that token being held (both the left/right variant of a modifier count - see the
/// module doc comment on the shared vocabulary). Grouped by token rather than
/// flattened to one row per VK: polling each L/R variant separately and forwarding
/// its own state as if it alone controlled the shared token meant that, with only one
/// physical side of a pair held, the other (unpressed) variant's poll would
/// immediately "release" the token again - a lone, perfectly steady Ctrl hold
/// self-oscillated pressed/released every ~75ms forever. A token counts as held iff
/// *any* of its variants is currently down.
const TRACKED_KEYS: &[(&str, &[VIRTUAL_KEY])] = &[
    ("Control", &[VK_LCONTROL, VK_RCONTROL]),
    ("Super", &[VK_LWIN, VK_RWIN]),
    ("Shift", &[VK_LSHIFT, VK_RSHIFT]),
    ("Alt", &[VK_LMENU, VK_RMENU]),
    ("Space", &[VK_SPACE]),
];

fn classify_vk(vk: u16) -> Option<&'static str> {
    match VIRTUAL_KEY(vk) {
        // The L/R-specific codes are what `WH_KEYBOARD_LL` normally reports for these
        // three modifiers, but the generic codes are kept as a fallback: with certain
        // IME/keyboard-layout states or other low-level hooks earlier in the chain, a
        // modifier can arrive as its generic VK_CONTROL/VK_SHIFT/VK_MENU code instead -
        // without this, that event would be silently unclassified and dropped, which
        // looks like the second key of a chord never being detected at all.
        VK_LCONTROL | VK_RCONTROL | VK_CONTROL => Some("Control"),
        VK_LWIN | VK_RWIN => Some("Super"),
        VK_LSHIFT | VK_RSHIFT | VK_SHIFT => Some("Shift"),
        VK_LMENU | VK_RMENU | VK_MENU => Some("Alt"),
        VK_SPACE => Some("Space"),
        _ => None,
    }
}

/// Records a token's press/release in `HELD_TOKENS` and forwards it - but only when
/// it's an actual state change. OS key-repeat resends `WM_KEYDOWN` for a held key many
/// times a second, and this is also what lets the reconciler below safely re-poll the
/// same keys on a timer without flooding the channel when nothing has changed.
fn update_and_send(token: &'static str, pressed: bool) {
    let changed = {
        let mut held = HELD_TOKENS.lock().unwrap();
        let already_held = held.contains(&token);
        if pressed && !already_held {
            held.push(token);
            true
        } else if !pressed && already_held {
            held.retain(|t| *t != token);
            true
        } else {
            false
        }
    };
    if changed {
        send_event(token, pressed);
    }
}

fn send_event(token: &'static str, pressed: bool) {
    if let Ok(guard) = KEY_SENDER.lock() {
        if let Some(sender) = guard.as_ref() {
            let _ = sender.send(RawKeyEvent {
                token: token.to_string(),
                pressed,
                sent_at: std::time::Instant::now(),
            });
        }
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let pressed = match wparam.0 as u32 {
            WM_KEYDOWN | WM_SYSKEYDOWN => Some(true),
            WM_KEYUP | WM_SYSKEYUP => Some(false),
            _ => None,
        };
        if let Some(pressed) = pressed {
            if let Some(token) = classify_vk(event.vkCode as u16) {
                update_and_send(token, pressed);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Polls physical modifier-key state directly as a backstop for hook events the OS
/// failed to deliver - see the module doc comment for why this is necessary. Runs for
/// the lifetime of the process, matching the hook thread's own "install once at
/// startup" lifecycle.
fn spawn_reconciler() {
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_millis(75));
        for entry in TRACKED_KEYS {
            let (token, vks) = *entry;
            let down = vks
                .iter()
                .any(|vk| unsafe { GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0 });
            update_and_send(token, down);
        }
    });
}

/// Installs the low-level keyboard hook on a dedicated thread and returns a channel
/// that yields every press/release of a token in the shared vocabulary. The thread
/// runs its own `GetMessageW` pump for the lifetime of the process - there is no
/// shutdown path in this version, matching the "install once at startup" lifecycle
/// of the rest of the dictation feature.
pub fn spawn_listener() -> Result<mpsc::UnboundedReceiver<RawKeyEvent>, String> {
    let (tx, rx) = mpsc::unbounded_channel();
    *KEY_SENDER.lock().map_err(|_| "key sender lock poisoned".to_string())? = Some(tx);

    let (ready_tx, ready_rx) = std_mpsc::channel::<Result<(), String>>();
    std::thread::spawn(move || unsafe {
        let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), None, 0) {
            Ok(hook) => hook,
            Err(e) => {
                let _ = ready_tx.send(Err(format!("SetWindowsHookExW failed: {}", e)));
                return;
            }
        };
        let _ = ready_tx.send(Ok(()));

        let mut msg = MSG::default();
        loop {
            let result = GetMessageW(&mut msg, Option::<HWND>::None, 0, 0);
            if result.0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // `hook` is intentionally never unhooked: the thread (and its message loop)
        // lives for the rest of the process, so the hook table entry needs no cleanup.
        let _ = hook;
    });

    match ready_rx.recv() {
        Ok(Ok(())) => {
            spawn_reconciler();
            Ok(rx)
        }
        Ok(Err(e)) => Err(e),
        Err(_) => Err("hook thread exited before signaling readiness".to_string()),
    }
}

/// Windows has no Input-Monitoring-style permission gate for low-level keyboard hooks.
pub fn permission_status() -> PermissionStatus {
    PermissionStatus::NotApplicable
}
