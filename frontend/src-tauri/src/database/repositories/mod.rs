pub mod calendar;
pub mod dictation;
pub mod local_api_settings;
pub mod microsoft_calendar;
// Moved to `skjald-core`; re-exported so `crate::database::repositories::<name>` still resolves.
pub use skjald_core::database::repositories::{
    dictionary, meeting, recording_extras, speaker, speaker_embeddings, summary, tag, transcript_confidence, transcript_edit,
    webhook,
};
pub mod setting;
pub mod transcript;
pub mod transcript_chunk;
pub mod webhook_delivery;
