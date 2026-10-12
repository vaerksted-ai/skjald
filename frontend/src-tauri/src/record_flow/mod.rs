//! Skjald v4 record flow: what the Processing and "Transcription failed"
//! screens need beyond the session commands.
//!
//! * [`partial`] - how much of the recording is transcribed, and why not all.
//! * [`failure`] - remembers why the live transcriber stopped early.
//! * [`events`] - payload builders for `outcome-written`, `outcome-failed`,
//!   `send-complete` and the retranscription events.
//! * [`cloud_process`] - a recording made in cloud mode, uploaded after Stop.
//! * [`transcribe_rest`] - `api_transcribe_rest`: transcribe only what is missing.

pub mod cloud_process;
pub mod events;
pub mod failure;
pub use skjald_core::partial;
pub mod transcribe_rest;
