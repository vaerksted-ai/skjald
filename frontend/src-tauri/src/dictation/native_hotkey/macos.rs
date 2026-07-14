//! macOS backend for the native modifier-only hotkey listener.
//!
//! Installs a passive (listen-only) `CGEventTap` on a dedicated thread with its own
//! `CFRunLoop`. A listen-only tap can only observe events, never block or modify them,
//! so normal typing and other apps'/the OS's own shortcuts are never affected. Requires
//! the Input Monitoring permission (TCC), checked up front via `IOHIDCheckAccess` so the
//! caller can fall back to the legacy accelerator-based shortcut instead of creating a
//! tap the OS will silently refuse to deliver events to.

use std::cell::Cell;

use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType, EventField,
};
use tokio::sync::mpsc;

use super::{PermissionStatus, RawKeyEvent};

const VK_SPACE: i64 = 0x31;

const K_IOHID_REQUEST_TYPE_LISTEN_EVENT: i32 = 1;
const K_IOHID_ACCESS_TYPE_GRANTED: i32 = 0;
const K_IOHID_ACCESS_TYPE_DENIED: i32 = 1;

// Order must match the flag checks in `spawn_listener`'s FlagsChanged handler below.
const MODIFIER_FLAG_TOKENS: [&str; 5] = ["Control", "Alt", "Shift", "Super", "Fn"];

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOHIDCheckAccess(request_type: i32) -> i32;
}

pub fn permission_status() -> PermissionStatus {
    match unsafe { IOHIDCheckAccess(K_IOHID_REQUEST_TYPE_LISTEN_EVENT) } {
        K_IOHID_ACCESS_TYPE_GRANTED => PermissionStatus::Granted,
        K_IOHID_ACCESS_TYPE_DENIED => PermissionStatus::Denied,
        _ => PermissionStatus::NotDetermined,
    }
}

pub fn spawn_listener() -> Result<mpsc::UnboundedReceiver<RawKeyEvent>, String> {
    if permission_status() != PermissionStatus::Granted {
        return Err("Input Monitoring permission not granted".to_string());
    }

    let (tx, rx) = mpsc::unbounded_channel::<RawKeyEvent>();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();

    std::thread::spawn(move || {
        // FlagsChanged events report the whole new modifier state, not which single key
        // changed, so the last-seen state per token is tracked to turn that into the same
        // press/release RawKeyEvent stream the Windows hook emits. The tap callback must be
        // `Fn`, so this needs interior mutability rather than a plain captured local.
        let last_state: Cell<[bool; 5]> = Cell::new([false; 5]);

        let tap = CGEventTap::new(
            CGEventTapLocation::HID,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            vec![CGEventType::FlagsChanged, CGEventType::KeyDown, CGEventType::KeyUp],
            move |_proxy: CGEventTapProxy, event_type, event| {
                match event_type {
                    CGEventType::FlagsChanged => {
                        let flags = event.get_flags();
                        let now = [
                            flags.contains(CGEventFlags::CGEventFlagControl),
                            flags.contains(CGEventFlags::CGEventFlagAlternate),
                            flags.contains(CGEventFlags::CGEventFlagShift),
                            flags.contains(CGEventFlags::CGEventFlagCommand),
                            flags.contains(CGEventFlags::CGEventFlagSecondaryFn),
                        ];
                        let prev = last_state.get();
                        for i in 0..MODIFIER_FLAG_TOKENS.len() {
                            if now[i] != prev[i] {
                                let _ = tx.send(RawKeyEvent {
                                    token: MODIFIER_FLAG_TOKENS[i].to_string(),
                                    pressed: now[i],
                                    sent_at: std::time::Instant::now(),
                                });
                            }
                        }
                        last_state.set(now);
                    }
                    CGEventType::KeyDown | CGEventType::KeyUp => {
                        let keycode = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                        if keycode == VK_SPACE {
                            let _ = tx.send(RawKeyEvent {
                                token: "Space".to_string(),
                                pressed: matches!(event_type, CGEventType::KeyDown),
                                sent_at: std::time::Instant::now(),
                            });
                        }
                    }
                    _ => {}
                }
                Some(event.clone())
            },
        );

        let tap = match tap {
            Ok(tap) => tap,
            Err(_) => {
                let _ = ready_tx.send(Err("CGEventTap::new failed".to_string()));
                return;
            }
        };

        let source = match tap.mach_port.create_runloop_source(0) {
            Ok(source) => source,
            Err(_) => {
                let _ = ready_tx.send(Err("failed to create run loop source for event tap".to_string()));
                return;
            }
        };

        let current = CFRunLoop::get_current();
        current.add_source(&source, unsafe { kCFRunLoopCommonModes });
        tap.enable();

        let _ = ready_tx.send(Ok(()));
        CFRunLoop::run_current();
    });

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(rx),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("event tap thread exited before signaling readiness".to_string()),
    }
}
