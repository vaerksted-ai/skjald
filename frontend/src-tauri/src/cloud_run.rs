//! Runs a meeting's audio through Skjald Cloud and stores what comes back as if the device had
//! produced it: transcript lines in the same shape, and the outcome as the markdown the local
//! writer produces, so `load_outcome`, Send and every screen read it unchanged.
//!
//! Cloud only happens when the person chose it ([`cloud_processing::effective`]) *and* a service
//! URL and token are stored here. Without both, nothing in this module is reached and no audio
//! leaves the device. There is no account system yet: the token is the app key the service was
//! configured with (`cloud/README.md`), and like the summary providers' keys it lives in the
//! settings table, i.e. unencrypted in the app's SQLite file (there is no keychain wrapper).
//! (Update: `cloud_account` now registers the install and obtains the token itself; a pasted
//! key still works and is never replaced.)

use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Runtime, State};

use crate::cloud_client::{run_to_completion, HttpCloudProcessor};
use crate::cloud_processing::{CloudError, JobRequest, JobStatus, ResultLine};
use crate::state::AppState;

pub const URL_KEY: &str = "cloud_url";
pub const TOKEN_KEY: &str = "cloud_token";

/// How long a cloud-written outcome is considered "just written". The Processing screen asks
/// for an outcome right after an import; without this it would rewrite the cloud's with the
/// local model (or fail, for someone with no local model).
const FRESH_FOR_SECONDS: i64 = 300;

/// The service URL (the `cloud_url` override, else the build's default) and the stored token,
/// when both exist. The token comes from `cloud_account` (install registration) or from
/// [`api_set_cloud_connection`] (a static beta key).
pub async fn connection(pool: &SqlitePool) -> Option<(String, String)> {
    let url = crate::cloud_account::service_url(pool).await?;
    let token = crate::cloud_account::stored_token(pool).await?;
    Some((url, token))
}

pub async fn is_configured(pool: &SqlitePool) -> bool {
    connection(pool).await.is_some()
}

/// The processor to use for this audio, or `None` when it stays on the device: Cloud was not
/// chosen, or there is no connection to send it to.
pub async fn processor_if_cloud(pool: &SqlitePool) -> Option<HttpCloudProcessor> {
    if crate::cloud_processing::effective(pool).await != crate::cloud_processing::ProcessOn::Cloud {
        return None;
    }
    let (url, token) = connection(pool).await?;
    // On iOS the upload goes through a background URLSession so it survives the app being
    // suspended (module `cloud_upload_ios`, written by the iOS upload work).
    #[cfg(target_os = "ios")]
    let processor = HttpCloudProcessor::with_transport(url, token, crate::cloud_upload_ios::transport());
    #[cfg(not(target_os = "ios"))]
    let processor = HttpCloudProcessor::new(url, token);
    Some(processor.with_refresher(std::sync::Arc::new(crate::cloud_account::InstallRefresher { pool: pool.clone() })))
}

/// What the cloud gave back, in the shapes the local pipeline persists.
pub struct CloudOutput {
    /// `(text, start_ms, end_ms)`, the tuples `create_scored_transcript_segments` takes.
    pub lines: Vec<(String, f64, f64)>,
    pub duration_seconds: f64,
    /// The outcome JSON, kept until the meeting exists to attach it to.
    pub outcome: Value,
}

/// Cloud lines are in seconds, the segment builders take milliseconds.
pub fn lines_to_tuples(lines: &[ResultLine]) -> Vec<(String, f64, f64)> {
    lines
        .iter()
        .filter(|l| !l.text.trim().is_empty())
        .map(|l| (l.text.clone(), l.start * 1000.0, l.end * 1000.0))
        .collect()
}

fn device_source(watch: bool) -> &'static str {
    if watch {
        "watch"
    } else if cfg!(target_os = "ios") {
        "iphone"
    } else {
        "mac"
    }
}

/// Uploads `audio_path`, waits for the transcript and outcome, and returns them. The service
/// deletes the uploaded audio as soon as it is transcribed, and the job once we have the
/// result. `language` is `None` or "auto" for detection. `progress` gets seconds transcribed
/// so far; `cancelled` is polled between status checks.
pub async fn transcribe_in_cloud(
    processor: &HttpCloudProcessor,
    audio_path: &Path,
    language: Option<&str>,
    from_watch: bool,
    summary_language: Option<String>,
    progress: impl FnMut(f64, f64) + Send,
    cancelled: impl Fn() -> bool + Send,
) -> Result<CloudOutput, CloudError> {
    transcribe_in_cloud_with(processor, audio_path, language, from_watch, summary_language, vec![], vec![], progress, cancelled).await
}

/// [`transcribe_in_cloud`] that also sends the personal vocabulary and the markers dropped
/// while recording (milliseconds from the start).
pub async fn transcribe_in_cloud_with(
    processor: &HttpCloudProcessor,
    audio_path: &Path,
    language: Option<&str>,
    from_watch: bool,
    summary_language: Option<String>,
    vocabulary: Vec<String>,
    markers_ms: Vec<u64>,
    mut progress: impl FnMut(f64, f64) + Send,
    cancelled: impl Fn() -> bool + Send,
) -> Result<CloudOutput, CloudError> {
    let audio_seconds = crate::record_flow::partial::probe_audio_duration(audio_path).unwrap_or(0.0);
    let request = JobRequest {
        language: language.filter(|l| !l.is_empty()).unwrap_or("auto").to_string(),
        vocabulary,
        markers_ms,
        source: device_source(from_watch).to_string(),
        summary_language,
    };
    let result = run_to_completion(
        processor,
        audio_path,
        &request,
        Duration::from_secs(3),
        |s: &JobStatus| progress(s.transcribed_until, audio_seconds),
        cancelled,
    )
    .await?;
    let lines = lines_to_tuples(&result.transcript);
    let last_end = result.transcript.iter().map(|l| l.end).fold(0.0, f64::max);
    Ok(CloudOutput { lines, duration_seconds: if audio_seconds > 0.0 { audio_seconds } else { last_end }, outcome: result.outcome })
}

// --- The outcome ----------------------------------------------------------------------

fn stamp(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn items(v: &Value, key: &str, with_owner: bool) -> String {
    let mut out = String::new();
    for item in v.get(key).and_then(Value::as_array).into_iter().flatten() {
        let Some(text) = item.get("text").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) else { continue };
        let at = item.get("t").and_then(Value::as_f64).map(|t| format!("[{}] ", stamp(t))).unwrap_or_default();
        // "Owner:" is the marker `webhooks::outcome::split_owner` reads, whatever the language.
        let owner = item
            .get("owner")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|o| with_owner && !o.is_empty())
            .map(|o| format!(" — Owner: {o}"))
            .unwrap_or_default();
        out.push_str(&format!("- {at}{text}{owner}\n"));
    }
    out
}

/// The outcome in the `standard_meeting` template's shape, which `parse_outcome_markdown` splits
/// into summary, decisions and actions.
pub fn outcome_to_markdown(outcome: &Value) -> String {
    let summary = outcome.get("summary").and_then(Value::as_str).unwrap_or("").trim();
    let mut md = format!("## Summary\n{summary}\n");
    let decisions = items(outcome, "decisions", false);
    if !decisions.is_empty() {
        md.push_str(&format!("\n## Key Decisions\n{decisions}"));
    }
    let actions = items(outcome, "actions", true);
    if !actions.is_empty() {
        md.push_str(&format!("\n## Action Items\n{actions}"));
    }
    md
}

/// Marks the stored result as the cloud's, so it can be told from the local writer's.
pub fn result_json(outcome: &Value) -> Value {
    json!({ "markdown": outcome_to_markdown(outcome), "source": "cloud" })
}

/// True when `result` is a cloud-written outcome stored less than [`FRESH_FOR_SECONDS`] ago.
pub fn cloud_outcome_is_fresh(result: Option<&str>, updated_at: chrono::DateTime<chrono::Utc>, now: chrono::DateTime<chrono::Utc>) -> bool {
    let is_cloud = result
        .and_then(|r| serde_json::from_str::<Value>(r).ok())
        .map_or(false, |v| v.get("source").and_then(Value::as_str) == Some("cloud"));
    is_cloud && (now - updated_at).num_seconds() < FRESH_FOR_SECONDS
}

/// Stores the cloud's outcome for `meeting_id` and does what the local writer does after a
/// success: name the meeting from the heading, refresh the markdown, tell the screens, and hand
/// over to the tag rule / "outcome ready" notification. A failure is stored and announced the
/// same way a local one is.
pub async fn store_outcome<R: Runtime>(app: &AppHandle<R>, pool: &SqlitePool, meeting_id: &str, outcome: &Value) -> Result<(), String> {
    use crate::database::repositories::meeting::MeetingsRepository;
    use crate::database::repositories::summary::SummaryProcessesRepository;

    let started_at = chrono::Utc::now();
    SummaryProcessesRepository::create_or_reset_process(pool, meeting_id, started_at)
        .await
        .map_err(|e| format!("Could not start saving the outcome: {e}"))?;
    let result = result_json(outcome);
    let markdown = result["markdown"].as_str().unwrap_or("").to_string();
    if outcome.get("summary").and_then(Value::as_str).map_or(true, |s| s.trim().is_empty()) {
        let msg = "The cloud returned no summary".to_string();
        let _ = SummaryProcessesRepository::update_process_failed(pool, meeting_id, started_at, &msg).await;
        crate::record_flow::events::emit_outcome_failed(app, meeting_id, &msg);
        return Err(msg);
    }
    match SummaryProcessesRepository::update_process_completed(pool, meeting_id, started_at, result, 0, 0.0).await {
        Ok(true) => {
            if let Some(name) = crate::summary::processor::extract_meeting_name_from_markdown(&markdown).filter(|n| !n.is_empty()) {
                let _ = MeetingsRepository::update_meeting_name(pool, meeting_id, &name).await;
            }
            crate::meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
            crate::record_flow::events::emit_outcome_written(app, meeting_id);
            tauri::async_runtime::spawn(crate::notifications::outcome_ready::handle_outcome_written(app.clone(), pool.clone(), meeting_id.to_string()));
            Ok(())
        }
        Ok(false) => Err("The outcome was replaced while it was being saved".to_string()),
        Err(e) => {
            let msg = format!("Could not save the outcome: {e}");
            crate::record_flow::events::emit_outcome_failed(app, meeting_id, &msg);
            Err(msg)
        }
    }
}

// --- Commands -------------------------------------------------------------------------

/// Stores the service URL and token. Choosing Cloud in Settings › Process on still decides
/// whether anything is sent; this only says where.
#[tauri::command]
pub async fn api_set_cloud_connection(state: State<'_, AppState>, url: String, token: String) -> Result<(), String> {
    let url = url.trim().trim_end_matches('/').to_string();
    if !(url.starts_with("https://") || url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1")) {
        // Audio and the token go here: never over plain http except to this machine.
        return Err("The service address must start with https://".to_string());
    }
    if token.trim().is_empty() {
        return Err("The token is empty".to_string());
    }
    let pool = state.db_manager.pool();
    crate::cloud_account::store_static_key(pool, &url, token.trim()).await.map_err(|e| e.to_string())
}

/// Forgets the connection; Cloud then resolves to Device again.
#[tauri::command]
pub async fn api_clear_cloud_connection(state: State<'_, AppState>) -> Result<(), String> {
    let pool = state.db_manager.pool();
    // Local only: `api_cloud_disconnect` also asks the service to delete its record.
    crate::cloud_account::clear_local(pool).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retention::set_setting;
    use crate::test_support::test_pool;
    use crate::webhooks::outcome::parse_outcome_markdown;

    fn outcome() -> Value {
        json!({
            "summary": "We agreed the launch plan.",
            "decisions": [{"t": 754.0, "text": "Launch on Friday", "owner": null}, {"t": null, "text": "Keep the price", "owner": null}],
            "actions": [{"t": 3725.0, "text": "Send the deck", "owner": "Anna"}, {"t": 30.0, "text": "Book a room", "owner": null}],
        })
    }

    #[test]
    fn the_outcome_reads_back_through_the_apps_own_parser() {
        let md = outcome_to_markdown(&outcome());
        let parsed = parse_outcome_markdown(&md);
        assert_eq!(parsed.summary.trim(), "We agreed the launch plan.");
        assert_eq!(parsed.decisions.len(), 2);
        assert_eq!(parsed.actions.len(), 2);
        // Moments and owners survive the trip through the markdown.
        let (t, text) = crate::webhooks::outcome::split_timestamp(&parsed.decisions[0]);
        assert_eq!((t, text.as_str()), (Some(754.0), "Launch on Friday"));
        let (t, rest) = crate::webhooks::outcome::split_timestamp(&parsed.actions[0]);
        assert_eq!(t, Some(3725.0));
        let (task, owner) = crate::webhooks::outcome::split_owner(&rest);
        assert_eq!((task.as_str(), owner.as_deref()), ("Send the deck", Some("Anna")));
        let (_, rest) = crate::webhooks::outcome::split_timestamp(&parsed.actions[1]);
        assert_eq!(crate::webhooks::outcome::split_owner(&rest).1, None);
    }

    #[test]
    fn empty_sections_are_left_out() {
        let md = outcome_to_markdown(&json!({"summary":"Short.","decisions":[],"actions":[]}));
        assert_eq!(md, "## Summary\nShort.\n");
    }

    #[test]
    fn stamps_use_hours_only_when_needed() {
        assert_eq!((stamp(59.9), stamp(754.0), stamp(3725.0)), ("00:59".into(), "12:34".into(), "1:02:05".into()));
    }

    #[test]
    fn cloud_lines_become_millisecond_tuples_and_blank_lines_are_dropped() {
        let t = lines_to_tuples(&[
            ResultLine { start: 1.5, end: 4.0, speaker: None, text: "hej".into() },
            ResultLine { start: 5.0, end: 6.0, speaker: None, text: "  ".into() },
        ]);
        assert_eq!(t, vec![("hej".to_string(), 1500.0, 4000.0)]);
    }

    #[test]
    fn only_a_recent_cloud_outcome_is_left_alone() {
        let now = chrono::Utc::now();
        let cloud = serde_json::to_string(&result_json(&outcome())).unwrap();
        let local = r###"{"markdown":"## Summary\nx"}"###;
        assert!(cloud_outcome_is_fresh(Some(&cloud), now - chrono::Duration::seconds(30), now));
        assert!(!cloud_outcome_is_fresh(Some(&cloud), now - chrono::Duration::seconds(900), now), "Write it up again must work later");
        assert!(!cloud_outcome_is_fresh(Some(local), now, now));
        assert!(!cloud_outcome_is_fresh(None, now, now));
    }

    #[tokio::test]
    async fn cloud_needs_a_connection_as_well_as_the_choice() {
        let pool = test_pool().await;
        set_setting(&pool, crate::cloud_processing::PROCESS_ON_KEY, "cloud").await.unwrap();
        assert!(processor_if_cloud(&pool).await.is_none(), "chosen but not connected: stays on the device");
        set_setting(&pool, URL_KEY, "https://cloud.example").await.unwrap();
        assert!(processor_if_cloud(&pool).await.is_none(), "a URL alone is not a connection");
        set_setting(&pool, TOKEN_KEY, "tok").await.unwrap();
        assert!(processor_if_cloud(&pool).await.is_some());
        set_setting(&pool, crate::cloud_processing::PROCESS_ON_KEY, "device").await.unwrap();
        assert!(processor_if_cloud(&pool).await.is_none(), "connected but not chosen: stays on the device");
    }
}
