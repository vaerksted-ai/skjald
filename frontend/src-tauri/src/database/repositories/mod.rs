pub mod calendar;
pub mod dictation;
pub mod dictionary;
pub mod local_api_settings;
pub mod meeting;
pub mod microsoft_calendar;
// Moved to `skjald-core`; re-exported so `crate::database::repositories::<name>` still resolves.
pub use skjald_core::database::repositories::{recording_extras, tag, webhook};
pub mod setting;
pub mod speaker;
pub mod speaker_embeddings;
pub mod summary;
pub mod transcript;
pub mod transcript_chunk;
pub mod transcript_confidence;
pub mod transcript_edit;
pub mod webhook_delivery;
