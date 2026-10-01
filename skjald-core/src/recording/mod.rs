//! Recording and Processing: start / pause / resume / stop, live transcript, consent gate,
//! persistence hold. Owned by the "recording" workstream.
//!
//! * [`consent`]   where you record: the rule table, the announcement setting (moved from the Tauri crate)
//! * [`gate`]      the persistence hold: nothing is kept until they agree (moved, now generic)
//! * [`journal`]   markers and notes, journaled as they are made (moved)
//! * [`session`]   the native recording engine over those pieces
//! * [`segmenter`], [`transcribe`], [`wav`], [`save`], [`health`]: its parts

pub mod consent;
pub mod gate;
pub mod health;
pub mod journal;
pub mod save;
pub mod segmenter;
pub mod session;
pub mod transcribe;
pub mod wav;

pub use session::{RecordingEngine, RecordingState, StartOptions, StopOutcome};
pub use transcribe::{TranscribedLine, Transcriber};
