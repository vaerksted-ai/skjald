//! Renders and writes `meeting.md` and keeps `metadata.json` in step. Moved to `skjald-core`
//! (`sharing::markdown`); re-exported so `crate::meeting_markdown::<fn>` still resolves.
pub use skjald_core::sharing::markdown::*;
