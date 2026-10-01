pub mod commands;

// Moved to `skjald-core`; re-exported so `crate::dictionary::<name>` still resolves.
pub use skjald_core::dictionary::{build_initial_prompt, contribute_correction, correction, suggest};
