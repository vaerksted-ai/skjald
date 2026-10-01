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
        .and_then(|f| crate::summary::metadata::read_detected_summary_language_from_metadata(std::path::Path::new(f)).ok().flatten())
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
    let coverage = crate::record_flow::partial::load_coverage(pool, meeting_id).await?;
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

#[tauri::command]
pub async fn api_get_audit_trail(
    state: tauri::State<'_, crate::state::AppState>,
    meeting_id: String,
) -> Result<Vec<AuditEvent>, String> {
    build_trail(state.db_manager.pool(), &meeting_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::recording_extras::{
        ConsentParticipant, ConsentRecord, RecordingExtras, RecordingExtrasRepository, TypedNote,
    };
    use crate::database::repositories::transcript_edit::TranscriptEditsRepository;
    use crate::database::repositories::webhook::WebhooksRepository;
    use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
    use crate::test_support::test_pool;

    async fn seed(pool: &SqlitePool) {
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, started_at, ended_at, diarization_status)
             VALUES ('m1', 'Standup', '2026-01-15T14:00:00+00:00', '2026-01-15T14:00:00+00:00',
                     '2026-01-15T14:02:00+00:00', '2026-01-15T14:50:00+00:00', 'completed')",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time) VALUES
             ('l1', 'm1', 'Secret budget talk', '2026-01-15T14:10:00+00:00', 1, 5),
             ('l2', 'm1', 'More secret talk', '2026-01-15T14:20:00+00:00', 6, 9)",
        )
        .execute(pool)
        .await
        .unwrap();
        TranscriptEditsRepository::set(pool, "m1", "l2", Some("Even more secret talk"), None).await.unwrap();
        RecordingExtrasRepository::save(
            pool,
            "m1",
            &RecordingExtras {
                consent: Some(ConsentRecord {
                    announced_at: "2026-01-15T14:02:30+00:00".into(),
                    region: "DE".into(),
                    language: "de".into(),
                    wording: "We record.".into(),
                    strict: true,
                    participants: vec![
                        ConsentParticipant { name: "Anna".into(), agreed: true },
                        ConsentParticipant { name: "Ben".into(), agreed: true },
                        ConsentParticipant { name: "Cem".into(), agreed: false },
                    ],
                }),
                notes: vec![TypedNote { t: 3.0, text: "note".into() }, TypedNote { t: 4.0, text: "note 2".into() }],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, end_time, processing_time, result)
             VALUES ('m1', 'completed', '2026-01-15T14:50:30+00:00', '2026-01-15T14:51:00+00:00', '2026-01-15T14:51:00+00:00', 42.5, '{}')",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO transcript_chunks (meeting_id, transcript_text, model, model_name, created_at)
             VALUES ('m1', 'x', 'builtin-ai', 'gemma3:1b', '2026-01-15T14:50:30+00:00')",
        )
        .execute(pool)
        .await
        .unwrap();
        let hook = WebhooksRepository::create_destination(pool, "Maskin", "https://hooks.maskin.ai/in", None, false, true)
            .await
            .unwrap();
        let d = WebhookDeliveriesRepository::create_pending_for_meeting(
            pool,
            &hook.id,
            "outcome.created",
            r#"{"outcome":{"summary":"x"},"consent":{}}"#,
            "metadata_only",
            Some("m1"),
        )
        .await
        .unwrap();
        WebhookDeliveriesRepository::record_attempt(pool, &d.id, "success", 1, None, None, Some(200), None).await.unwrap();
    }

    #[tokio::test]
    async fn the_trail_is_derived_ordered_and_holds_no_transcript_text() {
        let pool = test_pool().await;
        seed(&pool).await;
        sqlx::query("UPDATE transcript_edits SET created_at = '2026-01-15T14:40:00+00:00'").execute(&pool).await.unwrap();

        let trail = build_trail(&pool, "m1").await.unwrap();

        let kinds: Vec<AuditKind> = trail.iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            vec![
                AuditKind::Started,     // 14:02:00
                AuditKind::Consent,     // 14:02:30
                AuditKind::Edited,      // 14:40
                AuditKind::Transcribed, // 14:50 (recording end)
                AuditKind::OutcomeWritten, // 14:51:00
                AuditKind::OutcomeSent, // delivered now
            ]
        );
        assert!(trail.windows(2).all(|w| ts(&w[0].at) <= ts(&w[1].at)), "sorted by time");

        let by = |k: AuditKind| trail.iter().find(|e| e.kind == k).unwrap().detail.clone();
        assert_eq!(by(AuditKind::Started)["source"], "recording");
        let consent = by(AuditKind::Consent);
        assert_eq!((consent["region"].as_str(), consent["strict"].as_bool()), (Some("DE"), Some(true)));
        assert_eq!((consent["participants"].as_i64(), consent["agreed"].as_i64()), (Some(3), Some(2)));
        let transcribed = by(AuditKind::Transcribed);
        assert_eq!((transcribed["lines"].as_i64(), transcribed["status"].as_str()), (Some(2), Some("complete")));
        let edited = by(AuditKind::Edited);
        assert_eq!((edited["lines"].as_i64(), edited["textCorrections"].as_i64(), edited["speakerChanges"].as_i64()), (Some(1), Some(1), Some(0)));
        let written = by(AuditKind::OutcomeWritten);
        assert_eq!(written["provider"], "builtin-ai");
        assert_eq!(written["model"], "gemma3:1b");
        assert_eq!(written["onDevice"], true);
        assert_eq!(written["notesMerged"], 2);
        assert_eq!(written["seconds"], 42.5);
        let sent = by(AuditKind::OutcomeSent);
        assert_eq!(sent["destination"], "Maskin");
        assert_eq!(sent["host"], "hooks.maskin.ai");
        assert_eq!(sent["sent"], "textOnly");
        assert_eq!(sent["consentIncluded"], true);
        assert_eq!(sent["status"], "success");
        assert_eq!(sent["statusCode"], 200);
        assert!(sent["trigger"].is_null());

        // Never transcript text, corrected or original, nor participants' names.
        let all = serde_json::to_string(&trail).unwrap();
        for secret in ["Secret budget", "secret talk", "Anna", "Cem"] {
            assert!(!all.contains(secret), "{secret} leaked into the audit trail: {all}");
        }
    }

    #[tokio::test]
    async fn a_transcript_send_says_so_and_a_failed_send_is_a_failed_send() {
        let pool = test_pool().await;
        seed(&pool).await;
        let hook = WebhooksRepository::create_destination(&pool, "CRM", "https://crm.example.com/h", None, true, false)
            .await
            .unwrap();
        let d = WebhookDeliveriesRepository::create_pending_for_meeting(
            &pool,
            &hook.id,
            "outcome.updated",
            r#"{"outcome":{},"transcript":[{"t":1,"text":"x"}]}"#,
            "full_content",
            Some("m1"),
        )
        .await
        .unwrap();
        WebhookDeliveriesRepository::record_attempt(&pool, &d.id, "failed", 3, None, Some("boom"), Some(500), None).await.unwrap();
        // transcription.completed names the meeting in its payload only.
        WebhookDeliveriesRepository::create_pending(
            &pool,
            &hook.id,
            "transcription.completed",
            r#"{"meeting_id":"m1","transcript_text":"words"}"#,
            "full_content",
        )
        .await
        .unwrap();

        let trail = build_trail(&pool, "m1").await.unwrap();
        let sent: Vec<&AuditEvent> = trail.iter().filter(|e| e.kind == AuditKind::OutcomeSent).collect();
        assert_eq!(sent.len(), 3);
        let updated = sent.iter().find(|e| e.detail["event"] == "outcome.updated").unwrap();
        assert_eq!(updated.detail["sent"], "withTranscript");
        assert_eq!(updated.detail["status"], "failed");
        assert_eq!(updated.detail["consentIncluded"], false);
        let completed = sent.iter().find(|e| e.detail["event"] == "transcription.completed").unwrap();
        assert_eq!(completed.detail["sent"], "withTranscript");
        assert!(!serde_json::to_string(&trail).unwrap().contains("words"));
    }

    #[tokio::test]
    async fn partial_and_failed_transcription_and_erasure_show_up() {
        let pool = test_pool().await;
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, transcription_error)
             VALUES ('m2', 'Broken', '2026-01-15T10:00:00+00:00', '2026-01-15T10:00:00+00:00', 'the model stopped')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO erasure_receipts (id, applied_at, mode) VALUES ('r1', '2026-01-15T12:00:00+00:00', 'replace')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO meeting_erasures (meeting_id, receipt_id, applied_at, mode, lines_removed, mentions_replaced, held)
             VALUES ('m2', 'r1', '2026-01-15T12:00:00+00:00', 'replace', 0, 4, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();

        let trail = build_trail(&pool, "m2").await.unwrap();
        let kinds: Vec<AuditKind> = trail.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, vec![AuditKind::Started, AuditKind::Transcribed, AuditKind::Erased]);
        assert_eq!(trail[1].detail["status"], "failed");
        assert_eq!(trail[1].detail["failure"], "the model stopped");
        assert_eq!(trail[2].detail["mentionsReplaced"], 4);
        assert_eq!(trail[2].detail["held"], false);

        assert!(build_trail(&pool, "missing").await.is_err());
    }
}
