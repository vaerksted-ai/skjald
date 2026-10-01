pub fn format_timestamp(seconds: f64) -> String {
    let total_seconds = seconds as u64;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let secs = total_seconds % 60;
    format!("{:02}:{:02}:{:02}", hours, minutes, secs)
}

/// Opens a URL or a file/folder path in the default app, the way Finder would. The Mac App Store build
/// asks NSWorkspace (the sandbox does not let an app run `/usr/bin/open`); other builds use `open`.
#[cfg(target_os = "macos")]
pub fn open_target(target: &str) -> Result<(), String> {
    #[cfg(feature = "mas")]
    {
        use objc::runtime::Object;
        use objc::{class, msg_send, sel, sel_impl};
        use std::ffi::CString;
        let c = CString::new(target).map_err(|e| e.to_string())?;
        unsafe {
            let s: *mut Object = msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()];
            let url: *mut Object = if target.starts_with('/') {
                msg_send![class!(NSURL), fileURLWithPath: s]
            } else {
                msg_send![class!(NSURL), URLWithString: s]
            };
            if url.is_null() {
                return Err(format!("Not a valid location: {}", target));
            }
            let workspace: *mut Object = msg_send![class!(NSWorkspace), sharedWorkspace];
            let ok: bool = msg_send![workspace, openURL: url];
            if !ok {
                return Err(format!("Could not open {}", target));
            }
        }
        Ok(())
    }
    #[cfg(not(feature = "mas"))]
    {
        std::process::Command::new("open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open {}: {}", target, e))
    }
}

/// Opens macOS System Settings to a specific privacy preference pane
#[cfg(target_os = "macos")]
#[tauri::command]
pub async fn open_system_settings(preference_pane: String) -> Result<(), String> {
    // Construct the URL for System Settings
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{}", preference_pane);

    open_target(&url).map_err(|e| format!("Failed to open system settings: {}", e))
} 