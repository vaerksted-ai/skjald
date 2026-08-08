pub mod commands;
pub mod keypair;

/// Platform string persisted alongside a device's identity row, matching the
/// design doc §5 `device.platform` values this migration supports:
/// `'macos' | 'windows' | 'linux' | 'ios'` -- Skjald's current shipping
/// targets (see `skjald/CLAUDE.md`). `"unknown"` is a defensive fallback for
/// any future build target, not an expected value today.
pub fn current_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else {
        "unknown"
    }
}
