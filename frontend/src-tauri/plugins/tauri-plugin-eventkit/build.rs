// Not JS-invokable - every command is called from the app's Rust code
// (`run_mobile_plugin`, see the app's eventkit.rs), so this list only documents the native
// commands.
const COMMANDS: &[&str] = &["status", "request_access", "events", "set_reminder_config"];

fn main() {
    tauri_plugin::Builder::new(COMMANDS)
        .ios_path("ios")
        .try_build()
        .unwrap();
}
