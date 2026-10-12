//! Privacy & data: erasure requests, the processing record, and per-session
//! audit trails. Everything here runs on the device.
//!
//! The logic lives in `skjald_core::settings::privacy` (shared with the native app); these modules are
//! the Tauri commands, and the tests that need the desktop crate's repositories.
//!
//! - `matching`, `files`: finding a name in text, and what an erasure does to a session's folder (core)
//! - [`erasure`]: `api_erasure_search`, `api_erasure_apply`, `api_list_erasure_receipts`
//! - [`record`]: `api_get_processing_record`
//! - [`audit`]: `api_get_audit_trail`
//! - [`wipe`]: `api_delete_everything`

pub mod audit;
pub mod erasure;
pub mod record;
pub mod wipe;

pub use skjald_core::settings::privacy::{files, matching};
