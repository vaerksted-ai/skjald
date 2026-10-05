//! The diagnostics log for Swift (`skjald_core::diag`): events and errors, one line each, kept on the device and sent
//! nowhere unless the person shares the file (Settings > Diagnostics). No meeting text, titles, names or audio belong in
//! a line: say what happened.

/// Adds a line. Safe to call before a core is open (it is ignored until the log has a folder).
#[uniffi::export]
pub fn diag_note(category: String, message: String) {
    skjald_core::diag::note(&category, &message);
}

/// The whole log as one shareable file (the older generation, then the current one), or none before the app data
/// folder is known.
#[uniffi::export]
pub fn diag_export() -> Option<String> {
    skjald_core::diag::export().map(|p| p.to_string_lossy().into_owned())
}

/// How many lines the log holds now.
#[uniffi::export]
pub fn diag_line_count() -> u64 {
    skjald_core::diag::read().lines().count() as u64
}

/// Deletes the log.
#[uniffi::export]
pub fn diag_clear() {
    skjald_core::diag::clear();
}
