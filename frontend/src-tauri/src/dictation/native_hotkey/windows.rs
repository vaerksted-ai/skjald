//! Windows backend for the native modifier-only hotkey listener.
//!
//! Installs a `WH_KEYBOARD_LL` low-level global keyboard hook on a dedicated thread
//! with its own Win32 message loop (required for low-level hooks to receive callbacks).
//! The hook proc only ever classifies and forwards events - it always calls
//! `CallNextHookEx` so normal typing and other apps'/the OS's own shortcuts are never
//! blocked or swallowed.

use std::sync::mpsc as std_mpsc;
use std::sync::Mutex;

use tokio::sync::mpsc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
    VK_RWIN, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage,
    HC_ACTION, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

use super::{PermissionStatus, RawKeyEvent};

static KEY_SENDER: Mutex<Option<mpsc::UnboundedSender<RawKeyEvent>>> = Mutex::new(None);

fn classify_vk(vk: u16) -> Option<&'static str> {
    match VIRTUAL_KEY(vk) {
        VK_LCONTROL | VK_RCONTROL => Some("Control"),
        VK_LWIN | VK_RWIN => Some("Super"),
        VK_LSHIFT | VK_RSHIFT => Some("Shift"),
        VK_LMENU | VK_RMENU => Some("Alt"),
        VK_SPACE => Some("Space"),
        _ => None,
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
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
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
        Ok(Ok(())) => Ok(rx),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("hook thread exited before signaling readiness".to_string()),
    }
}

/// Windows has no Input-Monitoring-style permission gate for low-level keyboard hooks.
pub fn permission_status() -> PermissionStatus {
    PermissionStatus::NotApplicable
}
