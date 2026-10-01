//! The channel the core uses to push events to the app (recording progress, transcript lines,
//! import progress, outcome written, ...). These are the same events, with the same names and
//! JSON payloads, that the Tauri app emits with `AppHandle::emit`.
//!
//! Core code takes a `&dyn skjald_core::host::Host`; here that is `FfiHost`, which forwards to
//! whatever listener Swift registered.

use crate::SkjaldCore;
use skjald_core::host::Host;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// Implemented in Swift. Called from Rust threads, so implementations must be thread-safe and
/// should hop to the main actor before touching UI state.
#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    /// `payload_json` is the event's payload serialised as JSON (camelCase keys, as the Tauri
    /// events carry them).
    fn on_event(&self, name: String, payload_json: String);
}

pub struct FfiHost {
    listener: RwLock<Option<Arc<dyn EventListener>>>,
    data_dir: PathBuf,
}

impl FfiHost {
    pub fn new(data_dir: PathBuf) -> Self {
        FfiHost { listener: RwLock::new(None), data_dir }
    }

    pub fn set_listener(&self, listener: Option<Arc<dyn EventListener>>) {
        if let Ok(mut slot) = self.listener.write() {
            *slot = listener;
        }
    }
}

impl Host for FfiHost {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        let listener = self.listener.read().ok().and_then(|slot| slot.clone());
        if let Some(listener) = listener {
            listener.on_event(event.to_string(), payload.to_string());
        }
    }

    fn app_data_dir(&self) -> PathBuf {
        self.data_dir.clone()
    }
}

#[uniffi::export]
impl SkjaldCore {
    /// Registers (or, with `None`, removes) the Swift object that receives core events.
    pub fn set_event_listener(&self, listener: Option<Arc<dyn EventListener>>) {
        self.host.set_listener(listener);
    }
}
