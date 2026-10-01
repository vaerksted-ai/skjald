//! "Someone asked to be removed": the Tauri commands. The search, the erasure and the receipts are
//! `skjald_core::settings::privacy::erasure`.

pub use skjald_core::settings::privacy::erasure::*;

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
struct ErasureProgress {
    done: usize,
    total: usize,
}

#[tauri::command]
pub async fn api_erasure_search(state: tauri::State<'_, crate::state::AppState>, query: String) -> Result<SearchResult, String> {
    search(state.db_manager.pool(), &query).await
}

/// Applies an erasure request. Emits `erasure-progress { done, total }`.
/// The name is used for this call only and is never stored or logged.
#[tauri::command]
pub async fn api_erasure_apply<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, crate::state::AppState>,
    query: String,
    mode: ErasureMode,
) -> Result<ErasureReceipt, String> {
    use tauri::{Emitter, Manager};
    let pool = state.db_manager.pool().clone();
    let roots = crate::retention::recordings_roots(&app).await;
    let emitter = app.clone();
    let run = run_erasure(&pool, &roots, &query, mode, move |done, total| {
        let _ = emitter.emit("erasure-progress", ErasureProgress { done, total });
    })
    .await?;

    // meeting.md is rebuilt from the database, so it goes once the rows are final.
    for id in &run.regenerate_markdown {
        crate::meeting_markdown::regenerate_meeting_markdown(&pool, id).await;
    }

    // Outcomes that had content removed were blanked; write them again now.
    let (mut queued, mut blanked) = (0, 0);
    for id in &run.rewrite_outcomes {
        match crate::api::session_commands::api_write_outcome(app.clone(), app.state::<crate::state::AppState>(), id.clone(), None)
            .await
        {
            Ok(_) => queued += 1,
            Err(e) => {
                blanked += 1;
                log::warn!("erasure: outcome of {} not rewritten, left blank: {}", id, e);
            }
        }
    }
    if !run.rewrite_outcomes.is_empty() {
        set_outcome_results(&pool, &run.receipt.id, queued, blanked)
            .await
            .map_err(|e| format!("Failed to save the receipt: {}", e))?;
    }
    get_receipt(&pool, &run.receipt.id)
        .await
        .map_err(|e| format!("Failed to read the receipt: {}", e))?
        .ok_or_else(|| "The receipt could not be read back".to_string())
}

#[tauri::command]
pub async fn api_list_erasure_receipts(state: tauri::State<'_, crate::state::AppState>) -> Result<Vec<ErasureReceipt>, String> {
    list_receipts(state.db_manager.pool()).await.map_err(|e| format!("Failed to load receipts: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::SqlitePool;
    use std::path::{Path, PathBuf};
    use crate::database::repositories::recording_extras::{
        ConsentParticipant, ConsentRecord, RecordingExtras, RecordingExtrasRepository, TypedNote,
    };
    use crate::database::repositories::speaker::SpeakersRepository;
    use crate::database::repositories::speaker_embeddings::SpeakerEmbeddingsRepository;
    use crate::database::repositories::transcript_edit::TranscriptEditsRepository;
    use crate::database::repositories::webhook::WebhooksRepository;
    use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
    use crate::test_support::test_pool;
    use std::sync::{Arc, Mutex};

    const NAME: &str = "Bergman";

    struct Fixture {
        root: PathBuf,
    }

    impl Fixture {
        fn folder(&self, name: &str) -> PathBuf {
            self.root.join(name)
        }
    }

    fn tmp_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skjald-erasure-run-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn meeting(pool: &SqlitePool, root: &Path, id: &str, title: &str, folder: &str, day: u32) {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("audio.mp4"), b"audio bytes").unwrap();
        std::fs::write(
            dir.join("transcripts.json"),
            serde_json::json!({"segments": [
                {"id": "s1", "text": "I am Bergman, ship it", "audio_start_time": 1.0},
                {"id": "s2", "text": "Bergman is right", "audio_start_time": 5.0},
                {"id": "s3", "text": "Unrelated", "audio_start_time": 9.0},
            ]})
            .to_string(),
        )
        .unwrap();
        std::fs::write(dir.join("metadata.json"), format!(r#"{{"meeting_name":"{title}"}}"#)).unwrap();
        std::fs::write(dir.join("meeting.md"), format!("# {title}\n\nBergman")).unwrap();
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, started_at, folder_path) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(title)
        .bind(format!("2026-09-{day:02}T10:00:00+00:00"))
        .bind(format!("2026-09-{day:02}T10:00:00+00:00"))
        .bind(format!("2026-09-{day:02}T10:00:00+00:00"))
        .bind(dir.to_string_lossy().to_string())
        .execute(pool)
        .await
        .unwrap();
    }

    /// Lines: l1 is Bergman's, l2 mentions her, l3 is Jonas's (corrected to mention her).
    async fn lines(pool: &SqlitePool, id: &str) {
        for (suffix, text, start, speaker) in [
            ("l1", "I am Bergman, ship it", 1.0, "sp-bergman"),
            ("l2", "Bergman is right", 5.0, "sp-jonas"),
            ("l3", "Unrelated", 9.0, "sp-jonas"),
        ] {
            sqlx::query(
                "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, speaker_id)
                 VALUES (?, ?, ?, '2026-09-01T10:00:00+00:00', ?, ?, ?)",
            )
            .bind(format!("{id}-{suffix}"))
            .bind(id)
            .bind(text)
            .bind(start)
            .bind(start + 2.0)
            .bind(speaker)
            .execute(pool)
            .await
            .unwrap();
        }
        // Corrections: an overlay on her own line (keeps the original beside it), and one on Jonas's.
        TranscriptEditsRepository::set(pool, id, &format!("{id}-l1"), Some("I am Bergman, ship it now"), None).await.unwrap();
        TranscriptEditsRepository::set(pool, id, &format!("{id}-l3"), Some("Ask Bergman about it"), None).await.unwrap();
    }

    /// Everything a session keeps that can hold the name.
    async fn extras(pool: &SqlitePool, id: &str) {
        RecordingExtrasRepository::save(
            pool,
            id,
            &RecordingExtras {
                consent: Some(ConsentRecord {
                    announced_at: "2026-09-01T10:00:00+00:00".into(),
                    region: "DE".into(),
                    language: "de".into(),
                    wording: "We record.".into(),
                    strict: true,
                    participants: vec![
                        ConsentParticipant { name: "Anna Bergman".into(), agreed: true },
                        ConsentParticipant { name: "Jonas".into(), agreed: true },
                    ],
                }),
                notes: vec![TypedNote { t: 3.0, text: "Call Bergman back".into() }],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO meeting_notes (meeting_id, notes_markdown, notes_json, created_at, updated_at) VALUES (?, 'Notes on Bergman', '[{\"text\":\"Bergman\"}]', 'x', 'x')")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result, result_backup, error, metadata)
             VALUES (?, 'completed', 'x', 'x', ?, ?, 'failed once for Bergman', '{\"who\":\"Bergman\"}')",
        )
        .bind(id)
        .bind(r#"{"markdown":"Summary: Bergman decided to ship.","summary_json":[{"content":[{"text":"Bergman"}]}]}"#)
        .bind(r#"{"markdown":"older Bergman"}"#)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO transcript_chunks (meeting_id, meeting_name, transcript_text, model, model_name, created_at) VALUES (?, 'Call with Bergman', 'Anna Bergman: I am Bergman, ship it', 'builtin-ai', 'gemma', 'x')")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
        let hook = WebhooksRepository::create_destination(pool, "Maskin", "https://hooks.maskin.ai/in", None, true, true)
            .await
            .unwrap();
        let d = WebhookDeliveriesRepository::create_pending_for_meeting(
            pool,
            &hook.id,
            "outcome.created",
            r#"{"outcome":{"summary":"Bergman decided"},"transcript":[{"speaker":"Anna Bergman","text":"I am Bergman"}]}"#,
            "full_content",
            Some(id),
        )
        .await
        .unwrap();
        WebhookDeliveriesRepository::record_attempt(pool, &d.id, "failed", 1, None, Some("Bergman not found"), Some(404), Some("no Bergman here"))
            .await
            .unwrap();
        // transcription.completed ties to the meeting only through its payload.
        WebhookDeliveriesRepository::create_pending(
            pool,
            &hook.id,
            "transcription.completed",
            &format!(r#"{{"meeting_id":"{id}","meeting_title":"Bergman","transcript_text":"I am Bergman"}}"#),
            "full_content",
        )
        .await
        .unwrap();
    }

    /// Three sessions with her in them (m1, m2, and optionally a held m3), one without (m4).
    async fn fixture(pool: &SqlitePool, with_held: bool) -> Fixture {
        let root = tmp_root();
        SpeakersRepository::create_speaker(pool, "sp-bergman", "Anna Bergman").await.unwrap();
        SpeakersRepository::create_speaker(pool, "sp-jonas", "Jonas").await.unwrap();
        sqlx::query("UPDATE speakers SET voiceprint = X'0102030405060708', embedding_model = 'titanet' WHERE id = 'sp-bergman'")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO dictations (id, text, created_at) VALUES ('d1', 'email Bergman about it', 'x'), ('d2', 'nothing', 'x')")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO dictionary (id, term, source, first_seen, last_seen, misheard) VALUES ('t1', 'Bergman', 'dictation', 'x', 'x', NULL), ('t2', 'Kubernetes', 'dictation', 'x', 'x', 'Bergman-netes')")
            .execute(pool)
            .await
            .unwrap();

        let mut ids = vec![("m1", "Standup with Bergman", "Standup Bergman", 5), ("m2", "Roadmap", "Roadmap", 6)];
        if with_held {
            ids.push(("m3", "Evidence: Bergman dispute", "Evidence", 7));
        }
        for (id, title, folder, day) in ids {
            meeting(pool, &root, id, title, folder, day).await;
            lines(pool, id).await;
            extras(pool, id).await;
            SpeakerEmbeddingsRepository::upsert_sample(pool, &format!("emb-{id}"), "sp-bergman", id, &[1, 2, 3, 4], "titanet")
                .await
                .unwrap();
        }
        if with_held {
            sqlx::query("UPDATE meetings SET held_at = '2026-09-08T00:00:00+00:00' WHERE id = 'm3'").execute(pool).await.unwrap();
        }
        // An unrelated session.
        meeting(pool, &root, "m4", "Planning", "Planning", 9).await;
        sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, speaker_id) VALUES ('m4-l1', 'm4', 'Nothing to see', 'x', 1, 'sp-jonas')")
            .execute(pool)
            .await
            .unwrap();
        // The file fixtures name her in every meeting folder; m4's must not.
        std::fs::write(root.join("Planning/transcripts.json"), r#"{"segments":[{"text":"Nothing to see"}]}"#).unwrap();
        std::fs::write(root.join("Planning/meeting.md"), "# Planning").unwrap();
        std::fs::write(root.join("Planning/metadata.json"), r#"{"meeting_name":"Planning"}"#).unwrap();
        Fixture { root }
    }

    /// Every text column of every table, for `needle` (ASCII case-insensitive).
    async fn rows_containing(pool: &SqlitePool, needle: &str) -> Vec<String> {
        let tables: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
                .fetch_all(pool)
                .await
                .unwrap();
        let mut found = Vec::new();
        for (table,) in tables {
            let cols: Vec<(i64, String, String)> = sqlx::query_as(&format!("SELECT cid, name, type FROM pragma_table_info('{table}')"))
                .fetch_all(pool)
                .await
                .unwrap();
            for (_, col, _) in cols {
                let (n,): (i64,) =
                    sqlx::query_as(&format!("SELECT COUNT(*) FROM \"{table}\" WHERE CAST(\"{col}\" AS TEXT) LIKE ?"))
                        .bind(format!("%{needle}%"))
                        .fetch_one(pool)
                        .await
                        .unwrap();
                if n > 0 {
                    found.push(format!("{table}.{col} ({n})"));
                }
            }
        }
        found
    }

    async fn count(pool: &SqlitePool, sql: &str) -> i64 {
        sqlx::query_as::<_, (i64,)>(sql).fetch_one(pool).await.unwrap().0
    }

    async fn run(pool: &SqlitePool, fx: &Fixture, query: &str, mode: ErasureMode) -> RunResult {
        let run = run_erasure(pool, &[fx.root.clone()], query, mode, |_, _| {}).await.unwrap();
        // The command does this after the run (meeting.md is rebuilt from the final rows).
        for id in &run.regenerate_markdown {
            crate::meeting_markdown::regenerate_meeting_markdown(pool, id).await;
        }
        run
    }

    #[tokio::test]
    async fn search_counts_lines_mentions_voice_prints_and_flags_holds() {
        let pool = test_pool().await;
        fixture(&pool, true).await;

        let r = search(&pool, "  bergman ").await.unwrap();

        assert_eq!(r.query, "bergman");
        let ids: Vec<&str> = r.matches.iter().map(|m| m.meeting_id.as_str()).collect();
        assert_eq!(ids, vec!["m3", "m2", "m1"], "newest first; the unrelated session is not a match");
        assert!(r.matches[0].held && !r.matches[1].held && !r.matches[2].held);
        // One line is hers per session; the rest of the mentions are elsewhere.
        assert!(r.matches.iter().all(|m| m.line_count == 1), "{:?}", r.matches);
        assert_eq!(r.total_lines, 3);
        // Title (m1 and m3), the other speaker's line and its correction, notes, consent, outcome, payloads, ...
        assert!(r.matches[2].mention_count >= 10, "{:?}", r.matches[2]);
        assert_eq!(r.voice_prints, 1);
        // Dictations ("email Bergman...") and vocabulary (a term and a misheard form).
        assert_eq!(r.other_mentions, 3);

        // Search never changes anything.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM erasure_receipts").await, 0);
        assert!(!rows_containing(&pool, NAME).await.is_empty());

        assert!(search(&pool, "B").await.is_err());
        assert!(search(&pool, "  ").await.is_err());
        assert!(search(&pool, "Nobody").await.unwrap().matches.is_empty());
    }

    #[tokio::test]
    async fn search_and_scrub_match_danish_names() {
        let pool = test_pool().await;
        let root = tmp_root();
        meeting(&pool, &root, "m1", "Møde med SØREN Ærø", "Moede", 5).await;
        sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time) VALUES ('a', 'm1', 'Hej søren og Sørensen', 'x', 1)")
            .execute(&pool)
            .await
            .unwrap();

        let r = search(&pool, "Søren").await.unwrap();
        assert_eq!(r.matches.len(), 1);
        assert_eq!(r.matches[0].mention_count, 2, "title + one word, not Sørensen");
        assert_eq!(search(&pool, "ærø").await.unwrap().matches.len(), 1);

        run_erasure(&pool, &[root.clone()], "Søren", ErasureMode::Replace, |_, _| {}).await.unwrap();
        let (title,): (String,) = sqlx::query_as("SELECT title FROM meetings WHERE id = 'm1'").fetch_one(&pool).await.unwrap();
        let (t,): (String,) = sqlx::query_as("SELECT transcript FROM transcripts").fetch_one(&pool).await.unwrap();
        assert_eq!(title, "Møde med [removed] Ærø");
        assert_eq!(t, "Hej [removed] og Sørensen");
    }

    #[tokio::test]
    async fn replace_keeps_the_lines_under_a_placeholder_and_scrubs_the_name_everywhere() {
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();

        let run = run_erasure(&pool, &[fx.root.clone()], NAME, ErasureMode::Replace, move |d, t| sink.lock().unwrap().push((d, t)))
            .await
            .unwrap();
        let r = &run.receipt;

        assert_eq!(*events.lock().unwrap(), vec![(0, 2), (1, 2), (2, 2)]);
        assert_eq!((r.mode, r.sessions_acted, r.lines_removed), (ErasureMode::Replace, 2, 0));
        assert!(r.mentions_replaced >= 20, "{}", r.mentions_replaced);
        assert_eq!(r.voice_prints_deleted, 1);
        assert_eq!(r.other_records_scrubbed, 3);
        assert!(r.skipped_held.is_empty() && r.complete);
        assert!(run.rewrite_outcomes.is_empty(), "replace keeps the outcome, scrubbed");

        // The lines stay, on a neutral speaker; the overlay's speaker is neutral too.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm1'").await, 3);
        let (name, voiceprint): (String, Option<Vec<u8>>) = sqlx::query_as(
            "SELECT s.display_name, s.voiceprint FROM transcripts t JOIN speakers s ON s.id = t.speaker_id WHERE t.id = 'm1-l1'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(name, "Speaker 1");
        assert_eq!(voiceprint, None);
        // Not linked across sessions.
        let (a, b): (String, String) = sqlx::query_as(
            "SELECT (SELECT speaker_id FROM transcripts WHERE id = 'm1-l1'), (SELECT speaker_id FROM transcripts WHERE id = 'm2-l1')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_ne!(a, b);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speakers WHERE display_name LIKE '%Bergman%'").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speaker_embeddings").await, 0);

        // Overlay text was scrubbed, not kept.
        let (edit,): (String,) = sqlx::query_as("SELECT text FROM transcript_edits WHERE line_id = 'm1-l3'").fetch_one(&pool).await.unwrap();
        assert_eq!(edit, "Ask [removed] about it");

        // The name is nowhere in the database.
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
        // Nor in the folders' text files; audio is untouched.
        for dir in ["Standup [removed]", "Roadmap"] {
            for file in ["transcripts.json", "metadata.json", "meeting.md"] {
                let text = std::fs::read_to_string(fx.folder(dir).join(file)).unwrap();
                assert!(!text.contains(NAME), "{dir}/{file}: {text}");
            }
            assert_eq!(std::fs::read(fx.folder(dir).join("audio.mp4")).unwrap(), b"audio bytes");
        }
        // The folder named after her was renamed and the database follows.
        assert!(!fx.folder("Standup Bergman").exists());
        let (folder,): (String,) = sqlx::query_as("SELECT folder_path FROM meetings WHERE id = 'm1'").fetch_one(&pool).await.unwrap();
        assert_eq!(PathBuf::from(folder), fx.folder("Standup [removed]"));

        // The unrelated session is untouched.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm4' AND transcript = 'Nothing to see'").await, 1);
        assert_eq!(std::fs::read_to_string(fx.folder("Planning").join("meeting.md")).unwrap(), "# Planning");

        // The receipt was saved, and holds no name.
        let saved = list_receipts(&pool).await.unwrap();
        assert_eq!(saved, vec![r.clone()]);

        // The audit trail of a touched session says so, with counts only.
        let trail = super::super::audit::build_trail(&pool, "m1").await.unwrap();
        let erased: Vec<_> = trail.iter().filter(|e| e.kind == super::super::audit::AuditKind::Erased).collect();
        assert_eq!(erased.len(), 1);
        assert_eq!(erased[0].detail["mode"], "replace");
        assert!(erased[0].detail["mentionsReplaced"].as_i64().unwrap() > 0);
    }

    #[tokio::test]
    async fn a_removed_person_leaves_the_stored_attendee_list_and_the_others_stay() {
        use crate::database::repositories::recording_extras::CalendarEventLink;
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;
        for (id, names) in [("m1", ["Anna Bergman", "Jonas"]), ("m4", ["Jonas", "Mette"])] {
            CalendarEventLink::parse("evt-1", "apple").unwrap().with_attendees(&names).store(&pool, id).await.unwrap();
        }
        let found = search(&pool, NAME).await.unwrap();
        assert!(found.matches.iter().any(|m| m.meeting_id == "m1"));
        assert!(!found.matches.iter().any(|m| m.meeting_id == "m4"), "a session without her is not a match");

        run(&pool, &fx, NAME, ErasureMode::Replace).await;

        // Her name is gone from the list (a scrubbed entry is not offered as a name), his stays.
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
        let m1 = CalendarEventLink::load(&pool, "m1").await.unwrap().unwrap();
        assert_eq!(m1.attendees, vec!["Jonas".to_string()]);
        // A session she is not in is untouched.
        let m4 = CalendarEventLink::load(&pool, "m4").await.unwrap().unwrap();
        assert_eq!(m4.attendees, vec!["Jonas".to_string(), "Mette".to_string()]);
    }

    #[tokio::test]
    async fn replace_is_idempotent() {
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;
        run(&pool, &fx, NAME, ErasureMode::Replace).await;

        let again = run(&pool, &fx, NAME, ErasureMode::Replace).await.receipt;

        assert_eq!(
            (again.sessions_acted, again.lines_removed, again.mentions_replaced, again.voice_prints_deleted, again.other_records_scrubbed),
            (0, 0, 0, 0, 0)
        );
        assert!(again.complete);
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm1'").await, 3);
    }

    #[tokio::test]
    async fn remove_lines_deletes_her_rows_and_overlay_and_blanks_outcomes_for_a_rewrite() {
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;

        let run = run(&pool, &fx, NAME, ErasureMode::RemoveLines).await;
        let r = &run.receipt;

        assert_eq!((r.sessions_acted, r.lines_removed), (2, 2));
        assert_eq!(r.voice_prints_deleted, 1);
        let mut rewrite = run.rewrite_outcomes.clone();
        rewrite.sort();
        assert_eq!(rewrite, vec!["m1".to_string(), "m2".to_string()]);

        // Her lines are gone for good, with the correction that sat on one of them.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE id IN ('m1-l1', 'm2-l1')").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcript_edits WHERE line_id IN ('m1-l1', 'm2-l1')").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm1'").await, 2);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speakers WHERE id = 'sp-bergman'").await, 0);

        // The old outcome and its input are gone, marked so the session says why.
        let (result, backup, status, error): (Option<String>, Option<String>, String, Option<String>) =
            sqlx::query_as("SELECT result, result_backup, status, error FROM summary_processes WHERE meeting_id = 'm1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((result, backup, status.as_str()), (None, None, "failed"));
        assert!(error.unwrap().contains("Write it again"));
        let (chunk,): (String,) = sqlx::query_as("SELECT transcript_text FROM transcript_chunks WHERE meeting_id = 'm1'").fetch_one(&pool).await.unwrap();
        assert_eq!(chunk, "");

        // Mentions elsewhere were scrubbed too, and nothing of her is left.
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
        // ...including her lines in the files.
        let t = std::fs::read_to_string(fx.folder("Roadmap").join("transcripts.json")).unwrap();
        assert!(!t.contains("I am") && !t.contains(NAME), "{t}");
        assert!(t.contains("Unrelated"));
        let md = std::fs::read_to_string(fx.folder("Roadmap").join("meeting.md")).unwrap();
        assert!(!md.contains("ship it") && !md.contains(NAME), "{md}");
    }

    #[tokio::test]
    async fn delete_sessions_removes_rows_folders_deliveries_and_voice_prints() {
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;

        let r = run(&pool, &fx, NAME, ErasureMode::DeleteSessions).await.receipt;

        assert_eq!((r.sessions_acted, r.lines_removed), (2, 0));
        assert_eq!(r.voice_prints_deleted, 1);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM meetings").await, 1);
        for table in [
            "transcripts",
            "transcript_edits",
            "transcript_chunks",
            "summary_processes",
            "meeting_notes",
            "meeting_typed_notes",
            "meeting_consent",
        ] {
            let n = count(&pool, &format!("SELECT COUNT(*) FROM {table} WHERE meeting_id != 'm4'")).await;
            assert_eq!(n, 0, "{table}");
        }
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM webhook_deliveries").await, 0, "including transcription.completed");
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speaker_embeddings").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speakers WHERE id = 'sp-bergman'").await, 0);
        assert!(!fx.folder("Standup Bergman").exists() && !fx.folder("Roadmap").exists());
        assert!(fx.folder("Planning").join("audio.mp4").exists());
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_session_on_hold_is_skipped_in_every_mode() {
        for mode in [ErasureMode::Replace, ErasureMode::RemoveLines, ErasureMode::DeleteSessions] {
            let pool = test_pool().await;
            let fx = fixture(&pool, true).await;
            let before_text = std::fs::read_to_string(fx.folder("Evidence").join("transcripts.json")).unwrap();

            let run = run(&pool, &fx, NAME, mode).await;
            let r = &run.receipt;

            assert_eq!(r.sessions_acted, 2, "{mode:?}");
            assert_eq!(r.skipped_held, vec![HeldSession { meeting_id: "m3".into(), title: "Evidence: Bergman dispute".into() }], "{mode:?}");
            assert!(!run.rewrite_outcomes.contains(&"m3".to_string()));

            // Untouched: rows, overlay, outcome, files, folder.
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm3'").await, 3, "{mode:?}");
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm3' AND speaker_id = 'sp-bergman'").await, 1);
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcript_edits WHERE meeting_id = 'm3'").await, 2);
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM summary_processes WHERE meeting_id = 'm3' AND result LIKE '%Bergman%'").await, 1);
            let (title,): (String,) = sqlx::query_as("SELECT title FROM meetings WHERE id = 'm3'").fetch_one(&pool).await.unwrap();
            assert_eq!(title, "Evidence: Bergman dispute");
            assert_eq!(std::fs::read_to_string(fx.folder("Evidence").join("transcripts.json")).unwrap(), before_text);
            assert!(fx.folder("Evidence").join("audio.mp4").exists());

            // Her voice keeps its row (and name) for the held session, but the voice print itself is gone.
            let (vp, n): (Option<Vec<u8>>, String) =
                sqlx::query_as("SELECT voiceprint, display_name FROM speakers WHERE id = 'sp-bergman'").fetch_one(&pool).await.unwrap();
            assert_eq!((vp, n.as_str()), (None, "Anna Bergman"));
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM speaker_embeddings").await, 0);
            assert_eq!(r.voice_prints_deleted, 1);

            // Nothing outside the held session mentions her any more.
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM meetings WHERE id != 'm3' AND title LIKE '%Bergman%'").await, 0);

            // The held session's audit trail records that the request skipped it.
            let trail = super::super::audit::build_trail(&pool, "m3").await.unwrap();
            let skipped = trail.iter().find(|e| e.kind == super::super::audit::AuditKind::Erased).unwrap();
            assert_eq!(skipped.detail["held"], true);

            // Running again does not touch it either, and finds nothing else.
            let again = run_erasure(&pool, &[fx.root.clone()], NAME, mode, |_, _| {}).await.unwrap().receipt;
            assert_eq!((again.sessions_acted, again.voice_prints_deleted), (0, 0), "{mode:?}");
            assert_eq!(again.skipped_held.len(), 1);
        }
    }

    #[tokio::test]
    async fn the_receipt_stores_no_name_and_lists_receipts_newest_first() {
        let pool = test_pool().await;
        let fx = fixture(&pool, true).await;
        let first = run(&pool, &fx, NAME, ErasureMode::Replace).await.receipt;
        let second = run(&pool, &fx, NAME, ErasureMode::Replace).await.receipt;

        let all = list_receipts(&pool).await.unwrap();
        assert_eq!(all.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec![second.id.as_str(), first.id.as_str()]);

        // Neither receipts nor the per-session record hold the searched name.
        for table in ["erasure_receipts", "meeting_erasures"] {
            let cols: Vec<(String,)> = sqlx::query_as(&format!("SELECT name FROM pragma_table_info('{table}')")).fetch_all(&pool).await.unwrap();
            for (col,) in cols {
                let n = count(&pool, &format!("SELECT COUNT(*) FROM {table} WHERE CAST({col} AS TEXT) LIKE '%{NAME}%'")).await;
                assert_eq!(n, 0, "{table}.{col}");
            }
        }
        // The held session's title is looked up when shown, and reads as removed once it is gone.
        assert_eq!(all[1].skipped_held[0].title, "Evidence: Bergman dispute");
        sqlx::query("DELETE FROM meetings WHERE id = 'm3'").execute(&pool).await.unwrap();
        assert_eq!(list_receipts(&pool).await.unwrap()[1].skipped_held[0].title, "Session removed");
    }

    #[tokio::test]
    async fn a_failing_session_leaves_the_receipt_incomplete_and_a_rerun_finishes_it() {
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;
        // Make one session's transaction fail: a trigger that rejects updates to its transcripts.
        sqlx::query("CREATE TRIGGER block BEFORE UPDATE ON transcripts WHEN NEW.meeting_id = 'm2' BEGIN SELECT RAISE(ABORT, 'blocked'); END")
            .execute(&pool)
            .await
            .unwrap();

        let err = run_erasure(&pool, &[fx.root.clone()], NAME, ErasureMode::Replace, |_, _| {}).await.err().unwrap();
        assert!(err.contains("run it again"), "{err}");
        let partial = list_receipts(&pool).await.unwrap().remove(0);
        assert!(!partial.complete);
        assert_eq!(partial.sessions_acted, 1);
        // m2 was rolled back whole: still fully as it was.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM meetings WHERE id = 'm2' AND title = 'Roadmap'").await, 1);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE speaker_id = 'sp-bergman' AND meeting_id = 'm2'").await, 1);

        sqlx::query("DROP TRIGGER block").execute(&pool).await.unwrap();
        let done = run(&pool, &fx, NAME, ErasureMode::Replace).await.receipt;
        assert!(done.complete);
        assert_eq!(done.sessions_acted, 1, "only what was left");
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
    }
}
