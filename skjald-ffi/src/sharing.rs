//! Share / export: send an outcome to a destination, PDF / Word / Markdown / mail export.
//!
//! Owned by the "sharing" feature. Thin wrappers over `skjald_core::sharing`. Types are
//! prefixed `Share` so they cannot collide with the settings feature's destination records.

use crate::{SkjaldCore, SkjaldError};
use skjald_core::database::models::WebhookDelivery;
use skjald_core::sharing::destinations as core_destinations;
use skjald_core::sharing::export as core_export;
use skjald_core::sharing::outcome::DeviceInfo;

/// The latest finished attempt to a destination. A failure stays until a later send succeeds.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ShareDestinationResult {
    pub ok: bool,
    /// "success" | "failed" | "pending"
    pub status: String,
    pub response_status_code: Option<i64>,
    pub last_error: Option<String>,
    pub attempt_count: i64,
    pub max_attempts: i64,
    /// RFC3339.
    pub at: String,
}

/// A named webhook the person added. The signing secret never leaves the core.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ShareDestination {
    pub id: String,
    pub name: String,
    pub url: String,
    pub send_transcript: bool,
    pub send_consent: bool,
    pub auto_tag: Option<String>,
    pub enabled: bool,
    pub last_result: Option<ShareDestinationResult>,
}

impl From<core_destinations::Destination> for ShareDestination {
    fn from(d: core_destinations::Destination) -> Self {
        ShareDestination {
            id: d.id,
            name: d.name,
            url: d.url,
            send_transcript: d.send_transcript,
            send_consent: d.send_consent,
            auto_tag: d.auto_tag,
            enabled: d.enabled,
            last_result: d.last_result.map(|r| ShareDestinationResult {
                ok: r.ok,
                status: r.status,
                response_status_code: r.response_status_code,
                last_error: r.last_error,
                attempt_count: r.attempt_count,
                max_attempts: r.max_attempts,
                at: r.at.to_rfc3339(),
            }),
        }
    }
}

/// One outcome delivery to a destination (the payload itself stays in the core).
#[derive(Debug, Clone, uniffi::Record)]
pub struct ShareDelivery {
    pub id: String,
    pub webhook_id: String,
    /// "outcome.created" | "outcome.updated" | ...
    pub event_type: String,
    /// "pending" | "success" | "failed"
    pub status: String,
    pub attempt_count: i64,
    pub max_attempts: i64,
    pub last_error: Option<String>,
    pub response_status_code: Option<i64>,
    /// RFC3339.
    pub updated_at: String,
    pub delivered_at: Option<String>,
    pub meeting_id: Option<String>,
}

impl From<WebhookDelivery> for ShareDelivery {
    fn from(d: WebhookDelivery) -> Self {
        ShareDelivery {
            id: d.id,
            webhook_id: d.webhook_id,
            event_type: d.event_type,
            status: d.status,
            attempt_count: d.attempt_count,
            max_attempts: d.max_attempts,
            last_error: d.last_error,
            response_status_code: d.response_status_code,
            updated_at: d.updated_at.to_rfc3339(),
            delivered_at: d.delivered_at.map(|t| t.to_rfc3339()),
            meeting_id: d.meeting_id,
        }
    }
}

/// What a PDF / Word / Markdown export contains.
#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct ShareExportOptions {
    pub outcome: bool,
    pub transcript: bool,
    /// Voices' names; off turns them into "Speaker A, B, C".
    pub speakers: bool,
    /// Adds the recording file to the exported files.
    pub recording: bool,
}

impl From<ShareExportOptions> for core_export::Include {
    fn from(o: ShareExportOptions) -> Self {
        core_export::Include { outcome: o.outcome, transcript: o.transcript, speakers: o.speakers, recording: o.recording }
    }
}

/// The email recap, for a native mail composer or a `mailto:` fallback.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ShareEmailDraft {
    pub subject: String,
    /// Plain text, actions on top.
    pub body: String,
    /// `mailto:?subject=...&body=...` with both percent-encoded.
    pub mailto: String,
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// The destinations, oldest first (the first one is the Send default), with their last result.
    pub async fn share_list_destinations(&self) -> Result<Vec<ShareDestination>, SkjaldError> {
        core_destinations::list_destinations(&self.pool)
            .await
            .map(|list| list.into_iter().map(Into::into).collect())
            .map_err(SkjaldError::from_display)
    }

    /// Sends a session's outcome to one destination. Returns after the first attempt (or up to
    /// 15 seconds), so the caller can say "Sent" or "did not get it yet". A failed send keeps
    /// retrying in the core for 24 hours while the app runs. `app_version` goes in the payload.
    pub async fn share_send_outcome(
        &self,
        meeting_id: String,
        webhook_id: String,
        app_version: String,
    ) -> Result<ShareDelivery, SkjaldError> {
        let device = DeviceInfo::current(app_version);
        core_destinations::send_outcome_now(&self.pool, &meeting_id, &webhook_id, &device)
            .await
            .map(Into::into)
            .map_err(SkjaldError::from_display)
    }

    /// Every outcome delivery for a session, newest first.
    pub async fn share_list_sends(&self, meeting_id: String) -> Result<Vec<ShareDelivery>, SkjaldError> {
        core_destinations::list_meeting_sends(&self.pool, &meeting_id)
            .await
            .map(|list| list.into_iter().map(Into::into).collect())
            .map_err(SkjaldError::from_display)
    }

    /// "Retry now". False when the delivery already succeeded.
    pub async fn share_retry_delivery(&self, delivery_id: String) -> Result<bool, SkjaldError> {
        core_destinations::retry_delivery(&self.pool, &delivery_id).await.map_err(SkjaldError::from_display)
    }

    /// Writes a PDF ("pdf"), Word ("docx") or Markdown ("md") export into the app's temporary
    /// folder and returns the file paths (plus the recording when asked for), ready for the
    /// system share sheet. Older exports there are removed.
    pub async fn share_export_files(
        &self,
        meeting_id: String,
        format: String,
        include: ShareExportOptions,
    ) -> Result<Vec<String>, SkjaldError> {
        let dir = std::env::temp_dir().join("skjald-exports");
        core_export::export_session(&self.pool, &dir, &meeting_id, &format, include.into())
            .await
            .map_err(SkjaldError::from_display)
    }

    /// The email recap: subject, plain-text body and the `mailto:` link.
    pub async fn share_email_draft(&self, meeting_id: String) -> Result<ShareEmailDraft, SkjaldError> {
        let (subject, body) = core_export::email_draft(&self.pool, &meeting_id)
            .await
            .map_err(SkjaldError::from_display)?;
        let mailto = core_export::mailto_for(&subject, &body);
        Ok(ShareEmailDraft { subject, body, mailto })
    }

    /// The outcome as plain text for Copy: title, date line, lede, Decided, To do.
    /// `done` holds the indices of the ticked actions.
    pub async fn share_copy_text(&self, meeting_id: String, done: Vec<u32>) -> Result<String, SkjaldError> {
        core_destinations::outcome_copy_text(&self.pool, &meeting_id, &done)
            .await
            .map_err(SkjaldError::from_display)
    }

    /// Whether the session has a consent record (the PDF row says "consent record" then).
    pub async fn share_has_consent(&self, meeting_id: String) -> Result<bool, SkjaldError> {
        skjald_core::database::repositories::recording_extras::RecordingExtrasRepository::load(&self.pool, &meeting_id)
            .await
            .map(|extras| extras.consent.is_some())
            .map_err(SkjaldError::from_display)
    }
}
