//! A session's audit trail: the Tauri command. The trail itself is `skjald_core::settings::privacy::audit`.

pub use skjald_core::settings::privacy::audit::*;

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
    use sqlx::SqlitePool;

    fn ts(s: &str) -> Option<chrono::DateTime<chrono::Utc>> {
        chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&chrono::Utc))
    }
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
