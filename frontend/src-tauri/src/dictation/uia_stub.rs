//! Non-Windows stand-in for the UI Automation glue. Post-dictation correction detection is
//! Windows-only for now; on other platforms this always reports "nothing observed", so
//! dictation behaves exactly as it did before correction detection existed.

pub struct FocusSnapshot {
    pub runtime_id: Vec<i32>,
    pub full_text: String,
}

pub fn snapshot_focused_element() -> Option<FocusSnapshot> {
    None
}

pub fn read_current_text(_runtime_id: &[i32]) -> Option<String> {
    None
}
