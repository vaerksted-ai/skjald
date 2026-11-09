// Not JS-invokable - every command is called from the app's Rust code
// (`run_mobile_plugin`), so this list only documents the native commands.
const COMMANDS: &[&str] = &[
    "next_event",
    "start_activity",
    "update_activity",
    "end_activity",
    "begin_background_work",
    "end_background_work",
    "reactivate_audio_session",
    "share_files",
    "generate",
    "cancel_generate",
    "protect_data",
    "passcode_status",
    "cloud_upload_start",
    "cloud_upload_wait",
    "cloud_upload_cancel",
    "cloud_upload_take",
    "cloud_upload_list",
    "cloud_apple_sign_in",
    "cloud_push_status",
    "cloud_poll_configure",
    "haptic",
    "keep_awake",
    "broadcast_info",
    "broadcast_present_picker",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS)
        .ios_path("ios")
        .try_build()
        .unwrap();
}
