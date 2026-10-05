//! What the Processing screen shows for a just-saved session.

use crate::database::repositories::recording_extras::RecordingExtrasRepository;
use crate::database::repositories::webhook::WebhooksRepository;
use crate::partial::load_coverage;
use crate::timeline::load_timeline_for;
use serde::Serialize;
use sqlx::SqlitePool;

/// What the Processing screen shows for a just-saved session.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingInfo {
    pub title: String,
    /// Seconds recorded.
    pub duration: f64,
    pub marker_count: usize,
    /// An imported file rather than a recording (changes the estimate sentence).
    pub imported: bool,
    pub tag: Option<String>,
    /// Destination name when the tag has an automatic rule.
    pub rule_destination: Option<String>,
    /// Seconds writing the outcome should take on this device.
    pub estimate_seconds: f64,
    /// Seconds of audio covered by the stored transcript (the last line's end);
    /// null when there is no transcript.
    pub transcribed_until: Option<f64>,
    /// Seconds of the saved audio file; null when there is none or its length is unknown.
    pub audio_duration: Option<f64>,
    /// Why transcription stopped early. Only set when `partial`.
    pub failure_reason: Option<String>,
    /// The transcript ends more than 10 s before the audio does.
    pub partial: bool,
    /// Transcribing was put off because the recording ended in the background; the Processing
    /// screen transcribes the rest by itself instead of showing a failure.
    pub deferred: bool,
}

/// Outcome-writing time per recorded second when this device has no history
/// yet: about 2 minutes for a 48-minute meeting (the design's reference).
const DEFAULT_OUTCOME_SECONDS_PER_SECOND: f64 = 120.0 / (48.0 * 60.0);

/// This device's real-time factor for writing outcomes: the median ratio of
/// summary processing time to recording length over past sessions.
async fn outcome_real_time_factor(pool: &SqlitePool) -> f64 {
    let rows: Vec<(f64, Option<String>, Option<String>, Option<f64>)> = sqlx::query_as(
        "SELECT sp.processing_time, m.started_at, m.ended_at,
                (SELECT MAX(t.audio_end_time) FROM transcripts t WHERE t.meeting_id = m.id)
         FROM summary_processes sp JOIN meetings m ON m.id = sp.meeting_id
         WHERE sp.status = 'completed' AND sp.processing_time > 0
         ORDER BY sp.updated_at DESC LIMIT 20",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
    let mut ratios: Vec<f64> = rows
        .into_iter()
        .filter_map(|(processing, started, ended, last_line)| {
            let length = match (started.as_deref().and_then(parse), ended.as_deref().and_then(parse)) {
                (Some(a), Some(b)) => (b - a).num_milliseconds() as f64 / 1000.0,
                _ => last_line.unwrap_or(0.0),
            };
            (length > 60.0).then(|| processing / length)
        })
        .collect();
    if ratios.is_empty() {
        return DEFAULT_OUTCOME_SECONDS_PER_SECOND;
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    ratios[ratios.len() / 2]
}

pub async fn get_processing_info(pool: &SqlitePool, meeting_id: &str) -> Result<ProcessingInfo, String> {
    let session = load_timeline_for(pool, Some(meeting_id))
        .await
        .map_err(|e| format!("Failed to load the session: {}", e))?
        .into_iter()
        .next()
        .ok_or_else(|| "Session not found".to_string())?;
    let extras = RecordingExtrasRepository::load(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load markers: {}", e))?;
    let rule_destination = match session.tag.as_deref() {
        Some(tag) => WebhooksRepository::find_by_auto_tag(pool, tag)
            .await
            .map_err(|e| format!("Failed to load the tag's rule: {}", e))?
            .map(|w| w.name.unwrap_or(w.url)),
        None => None,
    };
    let duration = session.duration.unwrap_or(0.0);
    let mut coverage = load_coverage(pool, meeting_id).await?;
    // A cloud job in flight is neither a failure nor "transcribe the rest by itself": the screen
    // shows its reels until `outcome-written` / `outcome-failed`.
    let cloud_in_flight = crate::cloud::jobs::is_in_flight(meeting_id);
    if cloud_in_flight {
        coverage.partial = false;
        coverage.failure_reason = None;
    }
    let estimate_seconds = if cloud_in_flight {
        crate::cloud::jobs::estimate_seconds(coverage.audio_duration.unwrap_or(duration))
    } else {
        duration * outcome_real_time_factor(pool).await
    };
    Ok(ProcessingInfo {
        title: session.title,
        duration,
        marker_count: extras.markers.len(),
        imported: matches!(session.status, Some("imported") | Some("watch")),
        tag: session.tag,
        rule_destination,
        estimate_seconds,
        transcribed_until: coverage.transcribed_until,
        audio_duration: coverage.audio_duration,
        deferred: coverage.partial && crate::partial::is_resumable(coverage.failure_reason.as_deref()),
        failure_reason: coverage.failure_reason,
        partial: coverage.partial,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn an_unknown_session_is_not_found() {
        let pool = test_pool().await;
        assert_eq!(get_processing_info(&pool, "nope").await, Err("Session not found".to_string()));
    }

    #[tokio::test]
    async fn without_history_the_estimate_uses_the_design_reference() {
        let pool = test_pool().await;
        assert_eq!(outcome_real_time_factor(&pool).await, DEFAULT_OUTCOME_SECONDS_PER_SECOND);
    }

    #[tokio::test]
    async fn a_cloud_job_in_flight_is_not_a_failure_and_is_not_deferred() {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, transcription_error) VALUES ('mc', 'M', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', ?)")
            .bind(crate::partial::DEFERRED_REASON)
            .execute(&pool)
            .await
            .unwrap();
        let _guard = crate::cloud::jobs::FlightGuard::begin("mc").unwrap();
        let info = get_processing_info(&pool, "mc").await.unwrap();
        assert!(!info.partial && !info.deferred && info.failure_reason.is_none());
        assert_eq!(info.estimate_seconds, crate::cloud::jobs::estimate_seconds(0.0));
    }
}
