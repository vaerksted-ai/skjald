//! Session screen logic (Outcome / Transcript / Notes, speakers, tags, corrections), moved out of
//! the Tauri crate. Owned by the "session" workstream.
//!
//! * `confidence` - the low-confidence threshold and its pure helpers.
//! * `outcome` - the stored summary markdown split into summary / decisions / actions.
//! * `view` - `get_session`: everything the Session screen shows.
//! * `actions` - what the screen can do: correct a line, name voices, add a note, retitle, delete.
//! * `ticks` - the to-do ticks, keyed by a hash of the item's text and stored in the database.

pub mod actions;
pub mod confidence;
pub mod outcome;
pub mod ticks;
pub mod view;

pub use actions::*;
pub use view::*;

use serde::{Deserialize, Serialize};

/// A meeting with its transcript lines, as the older desktop commands return it.
#[derive(Debug, Serialize, Deserialize)]
pub struct MeetingDetails {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub transcripts: Vec<MeetingTranscript>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MeetingTranscript {
    pub id: String,
    pub text: String,
    pub timestamp: String,
    // Recording-relative timestamps for audio-transcript synchronization
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_start_time: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_end_time: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_name: Option<String>,
}

/// Diarization names new voices "Speaker 1", "Speaker 2", …
pub fn is_placeholder_name(name: &str) -> bool {
    let name = name.trim();
    name.strip_prefix("Speaker ")
        .map(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase()))
        .unwrap_or(false)
}
