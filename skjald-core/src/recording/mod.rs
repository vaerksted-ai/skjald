//! Recording and Processing: start / pause / resume / stop, live transcript, consent gate,
//! persistence hold. Owned by the "recording" workstream.
//!
//! * [`consent`]   where you record: the rule table, the announcement setting (moved from the Tauri crate)
//! * [`gate`]      the persistence hold: nothing is kept until they agree (moved, now generic)
//! * [`journal`]   markers and notes, journaled as they are made (moved)
//! * [`lines`]     the live transcript, journaled line by line so a killed app keeps it
//! * [`session`]   the native recording engine over those pieces
//! * [`recover`]   a take that never reached Stop (crash recovery)
//! * [`broadcast_ring`] the iOS broadcast extension's hand-off of other apps' audio (docs/IOS_SYSTEM_AUDIO.md)
//! * [`compact`]   the WAV replaced by a verified AAC copy after Stop
//! * [`segmenter`], [`transcribe`], [`wav`], [`save`], [`health`]: its parts

pub mod broadcast_ring;
pub mod compact;
pub mod consent;
pub mod gate;
pub mod health;
pub mod journal;
pub mod lines;
pub mod recover;
pub mod save;
pub mod segmenter;
pub mod session;
pub mod transcribe;
#[cfg(all(test, feature = "vad"))]
mod vad_eval;
pub mod wav;

pub use session::{RecordingEngine, RecordingState, StartOptions, StopOutcome};
pub use transcribe::{TranscribedLine, Transcriber};
