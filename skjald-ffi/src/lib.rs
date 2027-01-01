//! The Swift-facing surface of Skjald's core.
//!
//! Thin on purpose: every function opens a door onto `skjald-core` and converts the result
//! into a UniFFI record. No behaviour lives here, so the Tauri app and the SwiftUI app cannot
//! disagree about what Skjald does.

use std::path::PathBuf;
use std::sync::Arc;

uniffi::setup_scaffolding!();

// One module per feature, so feature work lands in its own file. lib.rs holds only the shared
// contract (SkjaldError, SkjaldCore, open_core, the home timeline); do not grow it per feature.
mod ask;
mod engines;
mod calendar;
mod diag;
mod cloud;
pub mod events;
mod home;
mod importing;
mod lifecycle;
mod onboarding;
pub mod outcome;
mod quotes;
mod recording;
mod sessions;
mod settings;
mod sharing;
mod watch;
mod speech;
mod sync;

pub use events::{EventListener, FfiHost};

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SkjaldError {
    #[error("{message}")]
    Failed { message: String },
}

impl SkjaldError {
    fn from_display(e: impl std::fmt::Display) -> Self {
        SkjaldError::Failed { message: e.to_string() }
    }
}

/// One recorded session on the Home timeline.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TimelineSession {
    pub id: String,
    pub title: String,
    /// RFC3339.
    pub started_at: String,
    pub ended_at: Option<String>,
    /// Seconds.
    pub duration: Option<f64>,
    pub languages: Vec<String>,
    pub tag: Option<String>,
    /// "sent" | "watch" | "imported" | "partial" | "writing" | "new", or none. The old one-word
    /// summary; Swift reads the four fields below instead.
    pub status: Option<String>,
    /// "recording" | "import" | "watch".
    pub source: String,
    /// "writing" | "partial" | "sent" | "imported" | "ready", or none (no outcome yet).
    pub state: Option<String>,
    /// "device" | "cloud", or none when not known (older meetings, no outcome yet).
    pub processed_on: Option<String>,
    /// The name of the destination that last received the outcome, for "SENT TO {name}".
    pub last_sent_to: Option<String>,
    /// Professional use: the "Person or case". Nil while the switch is off.
    pub subject: Option<String>,
    /// Professional use: RFC3339 time the write-up was marked Reviewed. Nil while it is a draft or the switch is off.
    pub reviewed_at: Option<String>,
    /// Professional use: the meeting is marked sensitive. False while the switch is off.
    pub sensitive: bool,
}

impl From<skjald_core::timeline::TimelineSession> for TimelineSession {
    fn from(s: skjald_core::timeline::TimelineSession) -> Self {
        TimelineSession {
            id: s.id,
            title: s.title,
            started_at: s.started_at,
            ended_at: s.ended_at,
            duration: s.duration,
            languages: s.languages,
            tag: s.tag,
            status: s.status.map(str::to_string),
            source: s.source,
            state: s.state.map(str::to_string),
            processed_on: s.processed_on,
            last_sent_to: s.last_sent_to,
            subject: s.subject,
            reviewed_at: s.reviewed_at,
            sensitive: s.sensitive,
        }
    }
}

/// What the Processing screen shows for a just-saved session.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ProcessingInfo {
    pub title: String,
    pub duration: f64,
    pub marker_count: u64,
    pub imported: bool,
    pub tag: Option<String>,
    pub rule_destination: Option<String>,
    pub estimate_seconds: f64,
    pub transcribed_until: Option<f64>,
    pub audio_duration: Option<f64>,
    pub failure_reason: Option<String>,
    pub partial: bool,
    /// Transcribing was put off because the recording ended in the background (not a failure).
    pub deferred: bool,
}

impl From<skjald_core::processing::ProcessingInfo> for ProcessingInfo {
    fn from(p: skjald_core::processing::ProcessingInfo) -> Self {
        ProcessingInfo {
            title: p.title,
            duration: p.duration,
            marker_count: p.marker_count as u64,
            imported: p.imported,
            tag: p.tag,
            rule_destination: p.rule_destination,
            estimate_seconds: p.estimate_seconds,
            transcribed_until: p.transcribed_until,
            audio_duration: p.audio_duration,
            failure_reason: p.failure_reason,
            partial: p.partial,
            deferred: p.deferred,
        }
    }
}

/// A handle on Skjald's data. Open it once at launch and keep it.
#[derive(uniffi::Object)]
pub struct SkjaldCore {
    /// Feature modules read this directly.
    pub(crate) pool: sqlx::SqlitePool,
    /// Pushes events to Swift. Core code that must emit takes `&dyn skjald_core::host::Host`;
    /// pass `self.host.as_ref()`.
    pub(crate) host: Arc<FfiHost>,
    /// The sync engine, made on first use (src/sync.rs). Sync is off unless the person turned it on.
    pub(crate) sync_engine: std::sync::Mutex<Option<Arc<skjald_core::sync::engine::Engine>>>,
}

/// Opens (creating and migrating if needed) the database at `db_path`. The database's folder is
/// the app data directory (`Host::app_data_dir`).
#[uniffi::export(async_runtime = "tokio")]
pub async fn open_core(db_path: String) -> Result<Arc<SkjaldCore>, SkjaldError> {
    let path = PathBuf::from(db_path);
    let pool = skjald_core::database::open_database(&path)
        .await
        .map_err(SkjaldError::from_display)?;
    let data_dir = path.parent().map(PathBuf::from).unwrap_or_default();
    skjald_core::diag::init(&data_dir);
    skjald_core::diag::note("app", "core opened");
    // The native app keeps the meeting's title as the person (or the default "Meeting - <date>") left it:
    // a finished write-up must not rename it.
    skjald_core::outcome::set_rename_meeting_from_outcome(false);
    Ok(Arc::new(SkjaldCore { pool, host: Arc::new(FfiHost::new(data_dir)), sync_engine: std::sync::Mutex::new(None) }))
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Every recorded session, newest first.
    pub async fn timeline(&self) -> Result<Vec<TimelineSession>, SkjaldError> {
        skjald_core::timeline::load_timeline(&self.pool)
            .await
            .map(|rows| rows.into_iter().map(Into::into).collect())
            .map_err(SkjaldError::from_display)
    }

    pub async fn processing_info(&self, meeting_id: String) -> Result<ProcessingInfo, SkjaldError> {
        skjald_core::processing::get_processing_info(&self.pool, &meeting_id)
            .await
            .map(Into::into)
            .map_err(SkjaldError::from_display)
    }
}
