// Not JS-invokable - every command is called from the app's Rust code
// (`run_mobile_plugin`), so this list only documents the native commands.
const COMMANDS: &[&str] = &["next_event", "acknowledge", "status", "set_context", "consent_progress", "notify_outcome_ready"];

fn main() {
    tauri_plugin::Builder::new(COMMANDS)
        .ios_path("ios")
        .try_build()
        .unwrap();
}
