//! Fallback backend for platforms without a native modifier-only listener implementation
//! (currently: Linux). Always reports unavailable so `install()` falls back to the legacy
//! accelerator-based push-to-talk shortcut.

use tokio::sync::mpsc;

use super::{PermissionStatus, RawKeyEvent};

pub fn spawn_listener() -> Result<mpsc::UnboundedReceiver<RawKeyEvent>, String> {
    Err("Native modifier-only dictation listener is not supported on this platform".to_string())
}

pub fn permission_status() -> PermissionStatus {
    PermissionStatus::NotApplicable
}
