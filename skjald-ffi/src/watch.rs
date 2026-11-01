//! Apple Watch capture: the phone's end, as the SwiftUI app sees it.
//!
//! Thin wrappers over `skjald_core::watch`. WatchConnectivity itself (receiving chunks, joining
//! them, sending the context, acknowledgements and progress messages) is Swift
//! (`Sources/Features/Watch/`); the rules, the import and the ordering (the session, its markers
//! and its consent record are stored before the watch is told it may delete its copy) are the core's.

use crate::{SkjaldCore, SkjaldError};
use skjald_core::database::repositories::recording_extras::ConsentParticipant;
use skjald_core::host::Host;
use skjald_core::importing::{self, ImportContext};
use skjald_core::cloud::processing;
use skjald_core::watch::{self, NextMeeting, WatchRecording, WatchSettings};
use std::sync::Arc;

/// One recording the watch sent, joined into a single file by Swift.
#[derive(Debug, Clone, uniffi::Record)]
pub struct WatchRecordingRecord {
    pub id: String,
    pub path: String,
    pub started_at_ms: f64,
    pub duration_seconds: f64,
    pub markers_seconds: Vec<f64>,
    pub consent_request_id: String,
    pub announced_at_ms: f64,
    pub announce_line: String,
}

/// Implemented in Swift: tells the watch it may delete its copy (`transferUserInfo`). Called
/// only once the session, the markers and the consent record are stored; throwing leaves the
/// recording in the inbox to be offered again.
#[uniffi::export(with_foreign)]
pub trait WatchAcknowledger: Send + Sync {
    fn acknowledge(&self, watch_id: String) -> Result<(), SkjaldError>;
}

#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct WatchSettingsRecord {
    pub upload_from_watch: bool,
    pub show_reminders: bool,
}

/// What the watch is told through the application context. Fields that are `None` are left as
/// they were on the watch.
#[derive(Debug, Clone, uniffi::Record)]
pub struct WatchContextRecord {
    pub announce: Option<bool>,
    pub strict: Option<bool>,
    pub announce_line: Option<String>,
    pub show_reminders: Option<bool>,
    pub upload_from_watch: Option<bool>,
    pub process_on: Option<String>,
    pub next_title: Option<String>,
    pub next_start_ms: Option<f64>,
    pub next_place: Option<String>,
}

/// The next calendar meeting, for the watch's complication.
#[derive(Debug, Clone, uniffi::Record)]
pub struct WatchNextMeeting {
    pub title: String,
    pub start_ms: f64,
    pub place: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct WatchCardPerson {
    pub name: String,
    pub agreed: bool,
}

/// "n of m agreed", to send to the watch.
#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct WatchConsentTally {
    pub agreed: u32,
    pub total: u32,
}

/// A watch session whose write-up is finished: who to tell.
#[derive(Debug, Clone, uniffi::Record)]
pub struct WatchOutcomeTarget {
    pub watch_id: String,
    pub title: String,
}

impl From<WatchSettings> for WatchSettingsRecord {
    fn from(s: WatchSettings) -> Self {
        WatchSettingsRecord { upload_from_watch: s.upload_from_watch, show_reminders: s.show_reminders }
    }
}

impl From<watch::WatchContext> for WatchContextRecord {
    fn from(c: watch::WatchContext) -> Self {
        WatchContextRecord {
            announce: c.announce,
            strict: c.strict,
            announce_line: c.announce_line,
            show_reminders: c.show_reminders,
            upload_from_watch: c.upload_from_watch,
            process_on: c.process_on,
            next_title: c.next_title,
            next_start_ms: c.next_start_ms,
            next_place: c.next_place,
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Imports one received watch recording (once), stores its markers and consent record, then
    /// calls `acknowledger`. Returns the session id. A repeat of the same recording finds its
    /// session and only redoes the idempotent steps. On any failure nothing is acknowledged.
    pub async fn watch_ingest(
        &self,
        recording: WatchRecordingRecord,
        acknowledger: Arc<dyn WatchAcknowledger>,
    ) -> Result<String, SkjaldError> {
        let ctx = ImportContext {
            host: self.host.clone(),
            pool: self.pool.clone(),
            recordings_dir: importing::default_recordings_dir(&self.host.app_data_dir()),
            engine: importing::engine(),
        };
        let rec = WatchRecording {
            id: recording.id,
            path: recording.path,
            started_at_ms: recording.started_at_ms,
            duration_seconds: recording.duration_seconds,
            markers_seconds: recording.markers_seconds,
            consent_request_id: recording.consent_request_id,
            announced_at_ms: recording.announced_at_ms,
            announce_line: recording.announce_line,
        };
        watch::ingest_recording(&ctx, &rec, |id| {
            acknowledger.acknowledge(id.to_string()).map_err(|e| anyhow::anyhow!("{e}"))
        })
        .await
        .map_err(SkjaldError::from_display)
    }

    pub async fn watch_settings(&self) -> WatchSettingsRecord {
        watch::load_settings(&self.pool).await.into()
    }

    /// Saves both switches and returns what was stored.
    pub async fn watch_set_settings(&self, settings: WatchSettingsRecord) -> Result<WatchSettingsRecord, SkjaldError> {
        watch::store_settings(
            &self.pool,
            WatchSettings { upload_from_watch: settings.upload_from_watch, show_reminders: settings.show_reminders },
        )
        .await
        .map(Into::into)
        .map_err(|message| SkjaldError::Failed { message })
    }

    /// What to put in the watch's application context. `processOn` is what actually happens ("cloud" only
    /// while Cloud is chosen and the phone is connected), so the watch's wording and routing match. It is
    /// "ask" while write-ups are on Ask each time and Cloud is connected: the answer is per meeting, so the
    /// watch words it neutrally and routes as for the phone.
    pub async fn watch_context(&self) -> WatchContextRecord {
        let current = processing::current(&self.pool).await;
        watch::build_context(&self.pool, processing::watch_process_on(&current)).await.into()
    }

    /// Remembers what only the UI knows (the announcement wording for the region, the next
    /// calendar meeting). `clear_next_meeting` with no `next_meeting` clears the complication's.
    pub async fn watch_sync_state(
        &self,
        announce_line: Option<String>,
        next_meeting: Option<WatchNextMeeting>,
        clear_next_meeting: bool,
    ) -> Result<(), SkjaldError> {
        if let Some(line) = announce_line {
            watch::store_announce_line(&self.pool, &line).await.map_err(|message| SkjaldError::Failed { message })?;
        }
        if let Some(n) = next_meeting {
            watch::set_next_meeting(Some(NextMeeting { title: n.title, start_ms: n.start_ms, place: n.place }));
        } else if clear_next_meeting {
            watch::set_next_meeting(None);
        }
        Ok(())
    }

    /// The participant card's state for the watch's request. Stores the list so the recording's
    /// consent record can name who agreed, and returns the tally to send back. `wording` is what
    /// the card showed and `language` the language it was shown in (English for a Cloud meeting);
    /// the consent record keeps both.
    pub fn watch_consent_progress(
        &self,
        request_id: String,
        participants: Vec<WatchCardPerson>,
        wording: Option<String>,
        language: Option<String>,
    ) -> WatchConsentTally {
        let people: Vec<ConsentParticipant> =
            participants.into_iter().map(|p| ConsentParticipant { name: p.name, agreed: p.agreed }).collect();
        let (agreed, total) = watch::consent_tally(&people);
        watch::remember_card_with_language(
            &request_id,
            watch::Card { participants: people, wording: wording.unwrap_or_default() },
            language,
        );
        WatchConsentTally { agreed, total }
    }

    /// For a watch session, the watch's id and the title: who to tell that its write-up is done.
    pub async fn watch_outcome_target(&self, meeting_id: String) -> Option<WatchOutcomeTarget> {
        watch::watch_id_for_meeting(&self.pool, &meeting_id)
            .await
            .map(|(watch_id, title)| WatchOutcomeTarget { watch_id, title })
    }

    /// The session already made from this watch recording, if any.
    pub async fn watch_meeting_for_id(&self, watch_id: String) -> Option<String> {
        watch::meeting_for_watch_id(&self.pool, &watch_id).await
    }
}
