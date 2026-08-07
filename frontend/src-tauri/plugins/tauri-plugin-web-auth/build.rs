// Not JS-invokable - both commands are called from Rust only (`run_mobile_plugin`), so this
// list only documents the two native commands the Swift plugin exposes.
const COMMANDS: &[&str] = &["open_url", "authenticate"];

fn main() {
    tauri_plugin::Builder::new(COMMANDS)
        .ios_path("ios")
        .try_build()
        .unwrap();
}
