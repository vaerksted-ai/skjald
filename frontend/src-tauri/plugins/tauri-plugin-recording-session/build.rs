// Not JS-invokable - every command is called from the app's Rust code
// (`run_mobile_plugin`), so this list only documents the native commands.
const COMMANDS: &[&str] = &[
    "next_event",
    "start_activity",
    "update_activity",
    "end_activity",
    "reactivate_audio_session",
    "share_files",
    "generate",
    "cancel_generate",
    "protect_data",
    "passcode_status",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS)
        .ios_path("ios")
        .try_build()
        .unwrap();
}
