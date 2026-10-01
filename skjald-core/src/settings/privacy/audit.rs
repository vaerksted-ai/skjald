//! A session's audit trail: what happened to it, when.
//!
//! Derived on demand from what the app already stores (the meeting row, consent
//! record, transcript and corrections, summary process, webhook deliveries,
//! erasure receipts), so sessions recorded before this existed have a trail too
//! and nothing has to be hooked into the recording or sending paths. It holds
//! counts, names of destinations and models, and dates. Never transcript text.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AuditKind {
    Started,
    Consent,
    Transcribed,
    Edited,
    OutcomeWritten,
    OutcomeSent,
    Erased,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AuditEvent {
    /// RFC3339.
    pub at: String,
    pub kind: AuditKind,
    /// Facts about the event. Keys depend on `kind`; see `build_trail`.
    pub detail: Value,
}

/// The language detected for the session's outcome, from the folder's `metadata.json`.
fn detected_language(folder: &std::path::Path) -> Option<String> {
    let raw = std::fs::read_to_string(folder.join("metadata.json")).ok()?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    value
        .get("detected_summary_language")?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn ts(s: &str) -> Option<DateTime<Utc>> {
    super::parse_ts(s)
}

fn string(row: &sqlx::sqlite::SqliteRow, col: &str) -> Result<Option<String>, sqlx::Error> {
    row.try_get::<Option<String>, _>(col)
}

/// Whether a provider runs on the device: true for the built-in model, false
/// for a cloud service, null for one that depends on its address (Ollama).
fn provider_on_device(provider: &str) -> Value {
    match provider.to_lowercase().as_str() {
        "builtin-ai" | "local-llama" | "localllama" => json!(true),
        "claude" | "openai" | "groq" | "openrouter" | "gemini" => json!(false),
        _ => Value::Null,
    }
}

/// The trail, oldest first. Events, and the keys of their `detail`:
///
/// - `started`: `source` ("recording" | "import"), `platform`, `languages` (codes)
/// - `consent`: `region`, `language`, `strict`, `participants`, `agreed`
///   (null when nobody was asked one by one)
/// - `transcribed`: `lines`, `status` ("complete" | "partial" | "failed"),
///   `diarization`, `failure` (the stored reason), `coveredUntil` (seconds),
///   `provider` / `model` (null: not recorded per session)
/// - `edited`: `lines` corrected, `textCorrections`, `speakerChanges`
/// - `outcomeWritten`: `status`, `provider`, `model` (null when not recorded),
///   `onDevice` (true / false / null when it depends on the address),
///   `notesMerged`, `seconds`
/// - `outcomeSent`: `destination`, `host`, `event` (`outcome.created`,
///   `outcome.updated`, `transcription.completed`), `sent` ("textOnly" |
///   "withTranscript"), `consentIncluded`, `status`, `attempts`, `statusCode`,
///   `trigger` (null: whether it was a click or a tag rule is not recorded)
/// - `erased`: `mode`, `linesRemoved`, `mentionsReplaced`, `held`, `receiptId`
pub async fn build_trail(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<AuditEvent>, String> {
    let db = |e: sqlx::Error| format!("Failed to load the audit trail: {e}");
    let mut events: Vec<(DateTime<Utc>, usize, AuditEvent)> = Vec::new();
    let mut push = |at: Option<DateTime<Utc>>, fallback: DateTime<Utc>, kind: AuditKind, detail: Value| {
        let at = at.unwrap_or(fallback);
        let order = events.len();
        events.push((at, order, AuditEvent { at: at.to_rfc3339(), kind, detail }));
    };

    let meeting = sqlx::query(
        "SELECT created_at, started_at, ended_at, source, platform, diarization_status, folder_path, transcription_error
         FROM meetings WHERE id = ?",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
    .map_err(db)?
    .ok_or_else(|| "Session not found".to_string())?;
    let created = string(&meeting, "created_at").map_err(db)?.as_deref().and_then(ts).unwrap_or_else(Utc::now);
    let started = string(&meeting, "started_at").map_err(db)?.as_deref().and_then(ts);
    let ended = string(&meeting, "ended_at").map_err(db)?.as_deref().and_then(ts);
    let folder = string(&meeting, "folder_path").map_err(db)?.filter(|f| !f.trim().is_empty());

    // Started.
    let languages: Vec<String> = folder
        .as_deref()
        .and_then(|f| detected_language(std::path::Path::new(f)))
        .into_iter()
        .collect();
    push(
        started,
        created,
        AuditKind::Started,
        json!({
            "source": string(&meeting, "source").map_err(db)?.unwrap_or_else(|| "recording".into()),
            "platform": string(&meeting, "platform").map_err(db)?,
            "languages": languages,
        }),
    );

    // Consent.
    if let Some(row) = sqlx::query("SELECT announced_at, region, language, strict, participants FROM meeting_consent WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .map_err(db)?
    {
        let participants: Vec<Value> =
            serde_json::from_str(&row.try_get::<String, _>("participants").map_err(db)?).unwrap_or_default();
        let agreed = participants.iter().filter(|p| p.get("agreed").and_then(|a| a.as_bool()).unwrap_or(false)).count();
        push(
            string(&row, "announced_at").map_err(db)?.as_deref().and_then(ts),
            started.unwrap_or(created),
            AuditKind::Consent,
            json!({
                "region": row.try_get::<String, _>("region").map_err(db)?,
                "language": row.try_get::<String, _>("language").map_err(db)?,
                "strict": row.try_get::<bool, _>("strict").map_err(db)?,
                "participants": participants.len(),
                "agreed": if participants.is_empty() { Value::Null } else { json!(agreed) },
            }),
        );
    }

    // Transcribed.
    let (lines, last_stamp): (i64, Option<String>) =
        sqlx::query_as("SELECT COUNT(*), MAX(timestamp) FROM transcripts WHERE meeting_id = ?")
            .bind(meeting_id)
            .fetch_one(pool)
            .await
            .map_err(db)?;
    let coverage = crate::partial::load_coverage(pool, meeting_id).await?;
    let failure = string(&meeting, "transcription_error").map_err(db)?.filter(|f| !f.trim().is_empty());
    if lines > 0 || failure.is_some() {
        let status = if lines == 0 {
            "failed"
        } else if coverage.partial {
            "partial"
        } else {
            "complete"
        };
        push(
            ended.or_else(|| last_stamp.as_deref().and_then(ts)),
            created,
            AuditKind::Transcribed,
            json!({
                "lines": lines,
                "status": status,
                "diarization": string(&meeting, "diarization_status").map_err(db)?,
                "failure": failure,
                "coveredUntil": coverage.transcribed_until,
                "provider": Value::Null,
                "model": Value::Null,
            }),
        );
    }

    // Edited.
    let (edits, text_edits, speaker_edits, last_edit): (i64, i64, i64, Option<String>) = sqlx::query_as(
        "SELECT COUNT(*), COALESCE(SUM(text IS NOT NULL), 0), COALESCE(SUM(speaker_id IS NOT NULL), 0), MAX(created_at)
         FROM transcript_edits WHERE meeting_id = ?",
    )
    .bind(meeting_id)
    .fetch_one(pool)
    .await
    .map_err(db)?;
    if edits > 0 {
        push(
            last_edit.as_deref().and_then(ts),
            created,
            AuditKind::Edited,
            json!({ "lines": edits, "textCorrections": text_edits, "speakerChanges": speaker_edits }),
        );
    }

    // Outcome written.
    if let Some(row) = sqlx::query(
        "SELECT status, updated_at, end_time, processing_time, result IS NOT NULL AS has_result,
                (SELECT model FROM transcript_chunks c WHERE c.meeting_id = sp.meeting_id) AS provider,
                (SELECT model_name FROM transcript_chunks c WHERE c.meeting_id = sp.meeting_id) AS model,
                (SELECT COUNT(*) FROM meeting_typed_notes n WHERE n.meeting_id = sp.meeting_id)
              + (SELECT COUNT(*) FROM meeting_notes n
                 WHERE n.meeting_id = sp.meeting_id AND COALESCE(TRIM(n.notes_markdown), '') != '') AS notes
         FROM summary_processes sp WHERE meeting_id = ?",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
    .map_err(db)?
    {
        let status: String = row.try_get("status").map_err(db)?;
        let provider = string(&row, "provider").map_err(db)?.filter(|p| !p.is_empty());
        let finished = if status.eq_ignore_ascii_case("completed") { string(&row, "end_time").map_err(db)? } else { None };
        push(
            finished.or(string(&row, "updated_at").map_err(db)?).as_deref().and_then(ts),
            created,
            AuditKind::OutcomeWritten,
            json!({
                "status": status.to_lowercase(),
                "provider": provider,
                "model": string(&row, "model").map_err(db)?.filter(|m| !m.is_empty()),
                "onDevice": provider.as_deref().map(provider_on_device).unwrap_or(Value::Null),
                "notesMerged": row.try_get::<i64, _>("notes").map_err(db)?,
                "seconds": row.try_get::<f64, _>("processing_time").ok().filter(|s| *s > 0.0),
            }),
        );
    }

    // Sent: outcome deliveries, and the transcription.completed webhook (which
    // carries the transcript when its destination allows).
    let deliveries = sqlx::query(
        "SELECT d.event_type, d.payload_mode, d.payload, d.status, d.attempt_count, d.response_status_code,
                d.created_at, d.delivered_at, w.name AS name, w.url AS url
         FROM webhook_deliveries d LEFT JOIN webhooks w ON w.id = d.webhook_id
         WHERE d.meeting_id = ?1 OR instr(d.payload, '\"meeting_id\":\"' || ?1 || '\"') > 0
         ORDER BY d.created_at",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    for d in &deliveries {
        let event: String = d.try_get("event_type").map_err(db)?;
        let status: String = d.try_get("status").map_err(db)?;
        let payload: Option<Value> = serde_json::from_str(&d.try_get::<String, _>("payload").map_err(db)?).ok();
        let key = |k: &str| payload.as_ref().and_then(|p| p.get(k)).is_some();
        let with_transcript = if event.starts_with("outcome.") {
            key("transcript") || (payload.is_none() && d.try_get::<String, _>("payload_mode").map_err(db)? == "full_content")
        } else {
            key("transcript_text")
        };
        let url = string(d, "url").map_err(db)?;
        let host = url.as_deref().map(|u| super::record::host_of(u).unwrap_or_else(|| u.to_string()));
        let destination = string(d, "name")
            .map_err(db)?
            .filter(|n| !n.trim().is_empty())
            .or_else(|| host.clone())
            .unwrap_or_else(|| "A destination that was removed".to_string());
        let at = if status == "success" { string(d, "delivered_at").map_err(db)? } else { None }
            .or(string(d, "created_at").map_err(db)?);
        push(
            at.as_deref().and_then(ts),
            created,
            AuditKind::OutcomeSent,
            json!({
                "destination": destination,
                "host": host,
                "event": event,
                "sent": if with_transcript { "withTranscript" } else { "textOnly" },
                "consentIncluded": key("consent"),
                "status": status,
                "attempts": d.try_get::<i64, _>("attempt_count").map_err(db)?,
                "statusCode": d.try_get::<Option<i64>, _>("response_status_code").map_err(db)?,
                "trigger": Value::Null,
            }),
        );
    }

    // Erased.
    let erasures = sqlx::query(
        "SELECT receipt_id, applied_at, mode, lines_removed, mentions_replaced, held
         FROM meeting_erasures WHERE meeting_id = ? ORDER BY applied_at",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    for e in &erasures {
        push(
            string(e, "applied_at").map_err(db)?.as_deref().and_then(ts),
            created,
            AuditKind::Erased,
            json!({
                "mode": e.try_get::<String, _>("mode").map_err(db)?,
                "linesRemoved": e.try_get::<i64, _>("lines_removed").map_err(db)?,
                "mentionsReplaced": e.try_get::<i64, _>("mentions_replaced").map_err(db)?,
                "held": e.try_get::<i64, _>("held").map_err(db)? != 0,
                "receiptId": e.try_get::<String, _>("receipt_id").map_err(db)?,
            }),
        );
    }

    events.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    Ok(events.into_iter().map(|(_, _, e)| e).collect())
}
