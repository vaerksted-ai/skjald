//! Vaerksted-auth-and-sync M3: "Skjald Enable sync flow" (design doc §6
//! steps 2-3). Wires M1's local device keypair (`identity/`) to
//! vaerksted-auth (M2, `maskin/apps/vaerksted-auth`): create/reuse an
//! identity, register this device, and cache the resulting device cert
//! locally so the device is "ready to sync."
//!
//! **Scope note:** this module stops at "device has a valid cert." It does
//! not push or pull any meeting data -- that's vaerksted-sync (M4), a
//! separate, not-yet-built relay. Nothing in this module (or its background
//! renewal worker) may ever gate any local recording/transcription/storage
//! command -- see `commands::get_sync_status`'s doc comment for the same
//! invariant M1's `identity` module already enforces.
pub mod challenge;
pub mod client;
pub mod commands;
pub mod engine;
pub mod outbox_worker;
pub mod refresh_token;
pub mod relay_client;
pub mod renewal;
pub mod ws_client;

/// Best-effort human-readable device name for the vaerksted-auth `display_name`
/// field (`enable_sync` and the renewal worker both need this). `sysinfo` is
/// already a dependency (see Cargo.toml's "System monitoring for resource
/// management" section) and exposes a static `host_name()` lookup, so no new
/// dependency (e.g. `whoami`) is needed for this. Falls back to the platform
/// string if the OS won't report a hostname (sandboxed/unusual environments)
/// -- this is a display label only, never used as an identifier.
pub fn device_display_name() -> String {
    sysinfo::System::host_name()
        .unwrap_or_else(|| format!("Skjald ({})", crate::identity::current_platform()))
}
