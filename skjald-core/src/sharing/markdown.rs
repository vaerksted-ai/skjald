//! `meeting.md` generation lives in `crate::meeting_markdown` (the session side moved it first);
//! re-exported so `sharing::markdown::...` paths keep working.

pub use crate::meeting_markdown::*;
