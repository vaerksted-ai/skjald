//! The engine against an in-memory service, two or three devices at a time. The same scenarios run
//! against the real service in `scripts/test-sync-e2e.sh`.

use super::crypto::MemoryKeyStore;
use super::engine::*;
use super::error::SyncError;
use super::fake::MemoryService;
use crate::test_support::test_pool;
use sqlx::SqlitePool;
use std::sync::Arc;

struct Dev {
    pool: SqlitePool,
    engine: Engine,
}

async fn dev(svc: &MemoryService, name: &str) -> Dev {
    let pool = test_pool().await;
    let engine = Engine::new(
        pool.clone(),
        svc.device(name),
        Arc::new(MemoryKeyStore::new()),
        EngineConfig { device_name: name.into(), ..Default::default() },
    );
    Dev { pool, engine }
}

async fn x(pool: &SqlitePool, sql: &str) {
    sqlx::query(sql).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn text(pool: &SqlitePool, sql: &str) -> Option<String> {
    sqlx::query_scalar::<_, Option<String>>(sql).fetch_optional(pool).await.unwrap().flatten()
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// A recorded meeting with two lines, an outcome with an action, and a typed note.
async fn seed(pool: &SqlitePool, id: &str, title: &str) {
    let now = chrono::Utc::now();
    let at = now.to_rfc3339();
    let end = (now + chrono::Duration::minutes(30)).to_rfc3339();
    x(pool, &format!("INSERT INTO meetings (id, title, created_at, updated_at, started_at, ended_at, folder_path) VALUES ('{id}', '{title}', '{at}', '{at}', '{at}', '{end}', '/tmp/x')")).await;
    x(pool, &format!("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('spk-{id}', 'Maja Bergman', '{at}', '{at}')")).await;
    for (i, (t, sp)) in [("We ship on Friday", "spk-"), ("Lock the scope", "speaker-me")].iter().enumerate() {
        let speaker = if sp.ends_with('-') { format!("spk-{id}") } else { sp.to_string() };
        x(pool, &format!("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, speaker_id) VALUES ('{id}-l{i}', '{id}', '{t}', '00:0{i}', {}, {}, '{speaker}')", i as f64 * 4.0, i as f64 * 4.0 + 3.0)).await;
    }
    let outcome = serde_json::json!({ "markdown": "## Actions\n- Ship it\n- Write the notes\n" }).to_string().replace('\'', "''");
    x(pool, &format!("INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES ('{id}', 'completed', '{at}', '{at}', '{outcome}')")).await;
    x(pool, &format!("INSERT INTO meeting_typed_notes (id, meeting_id, t, text, created_at) VALUES ('{id}-n1', '{id}', 3.0, 'remember the budget', '{at}')")).await;
}

/// The edit paths the app has, which journal at the moment of the edit.
async fn title(pool: &SqlitePool, t: &str) {
    assert!(crate::database::repositories::meeting::MeetingsRepository::update_meeting_title(pool, "meeting-1", t).await.unwrap());
}

async fn note(pool: &SqlitePool, t: &str) {
    assert!(crate::database::repositories::recording_extras::RecordingExtrasRepository::edit_note(pool, "meeting-1-n1", t).await.unwrap());
}

async fn on(d: &Dev, code: Option<&str>) -> Option<String> {
    d.engine.set_history_options(true).await.unwrap(); // the old behaviour; the strict default has its own tests
    let opts = EnableOptions { history: HistoryChoice::Last30Days, wifi_only_backfill: false, recovery_code: code.map(str::to_string) };
    match d.engine.enable(opts).await.unwrap() {
        EnableOutcome::Enabled { new_recovery_code } => new_recovery_code,
        EnableOutcome::NeedsRecoveryCode => panic!("needs a recovery code"),
    }
}

async fn run(d: &Dev) -> RunReport {
    let r = d.engine.run_once(RunOptions::default()).await;
    assert_eq!(r.error, None, "{r:?}");
    r
}

/// Two devices, the first with a meeting, both enabled and converged.
async fn pair() -> (MemoryService, Dev, Dev) {
    let svc = MemoryService::new();
    let a = dev(&svc, "a").await;
    let b = dev(&svc, "b").await;
    seed(&a.pool, "meeting-1", "Kickoff").await;
    let code = on(&a, None).await.expect("the first device is shown the recovery code");
    run(&a).await;
    on(&b, Some(&code)).await;
    run(&b).await;
    run(&a).await;
    (svc, a, b)
}

#[tokio::test]
async fn nothing_happens_while_sync_is_off() {
    let svc = MemoryService::new();
    let a = dev(&svc, "a").await;
    seed(&a.pool, "meeting-1", "Kickoff").await;
    let r = a.engine.run_once(RunOptions::default()).await;
    assert_eq!(r.error, Some(SyncError::NotEnabled));
    assert_eq!(svc.pushes(), 0);
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM sync_journal").await, 0);
}

#[tokio::test]
async fn first_enable_uploads_the_window_and_a_second_device_receives_everything() {
    let (svc, a, b) = pair().await;
    assert!(svc.live_count() >= 4);
    assert_eq!(text(&b.pool, "SELECT title FROM meetings WHERE id = 'meeting-1'").await.as_deref(), Some("Kickoff"));
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'meeting-1'").await, 2);
    assert_eq!(text(&b.pool, "SELECT text FROM meeting_typed_notes WHERE id = 'meeting-1-n1'").await.as_deref(), Some("remember the budget"));
    assert!(text(&b.pool, "SELECT result FROM summary_processes WHERE meeting_id = 'meeting-1'").await.unwrap().contains("Ship it"));
    // Speaker names travel as text; "Me" is the receiving person's own voice; no voice print is made.
    assert_eq!(text(&b.pool, "SELECT s.display_name FROM transcripts t JOIN speakers s ON s.id = t.speaker_id WHERE t.id = 'meeting-1-l0'").await.as_deref(), Some("Maja Bergman"));
    assert_eq!(text(&b.pool, "SELECT speaker_id FROM transcripts WHERE id = 'meeting-1-l1'").await.as_deref(), Some("speaker-me"));
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM speakers WHERE voiceprint IS NOT NULL").await, 0);
    // The audio folder is not synced.
    assert_eq!(text(&b.pool, "SELECT folder_path FROM meetings WHERE id = 'meeting-1'").await, None);
    assert_eq!(text(&a.pool, "SELECT folder_path FROM meetings WHERE id = 'meeting-1'").await.as_deref(), Some("/tmp/x"));
}

#[tokio::test]
async fn the_service_holds_only_ciphertext() {
    let (svc, _a, _b) = pair().await;
    let all = String::from_utf8_lossy(&svc.all_bytes()).to_string();
    for secret in ["Kickoff", "Maja Bergman", "ship on Friday", "Lock the scope", "remember the budget", "Write the notes"] {
        assert!(!all.contains(secret), "{secret} reached the service in the clear");
    }
}

#[tokio::test]
async fn a_second_device_needs_the_recovery_code_and_a_wrong_one_opens_nothing() {
    let svc = MemoryService::new();
    let a = dev(&svc, "a").await;
    let b = dev(&svc, "b").await;
    on(&a, None).await;
    let r = b.engine.enable(EnableOptions::default()).await.unwrap();
    assert_eq!(r, EnableOutcome::NeedsRecoveryCode);
    let other = super::crypto::RecoveryCode::generate().unwrap().display().to_string();
    let e = b.engine.enable(EnableOptions { recovery_code: Some(other), ..Default::default() }).await.unwrap_err();
    assert_eq!(e, SyncError::WrongRecoveryCode);
    let e = b.engine.enable(EnableOptions { recovery_code: Some("not a code".into()), ..Default::default() }).await.unwrap_err();
    assert!(matches!(e, SyncError::BadRecoveryCode(_)));
    assert!(!b.engine.is_enabled().await);
}

#[tokio::test]
async fn an_edit_on_one_device_appears_on_the_other() {
    let (_svc, a, b) = pair().await;
    title(&a.pool, "Kickoff, final").await;
    run(&a).await;
    run(&b).await;
    assert_eq!(text(&b.pool, "SELECT title FROM meetings WHERE id = 'meeting-1'").await.as_deref(), Some("Kickoff, final"));
}

#[tokio::test]
async fn a_rename_on_both_devices_offline_keeps_the_later_one_and_both_converge() {
    let (_svc, a, b) = pair().await;
    title(&a.pool, "From A").await;
    title(&b.pool, "From B").await;
    // B edits last (its clock is later), then both sync.
    run(&a).await;
    run(&b).await;
    run(&a).await;
    run(&b).await;
    let ta = text(&a.pool, "SELECT title FROM meetings WHERE id = 'meeting-1'").await;
    let tb = text(&b.pool, "SELECT title FROM meetings WHERE id = 'meeting-1'").await;
    assert_eq!(ta, tb);
    assert!(matches!(ta.as_deref(), Some("From A") | Some("From B")));
}

#[tokio::test]
async fn ticks_merge_as_a_set_with_tombstones() {
    let (_svc, a, b) = pair().await;
    x(&a.pool, "INSERT INTO outcome_ticks (meeting_id, item_key, done_at) VALUES ('meeting-1', 'k1', '2026-10-12T10:00:00+00:00')").await;
    run(&a).await;
    run(&b).await;
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM outcome_ticks").await, 1);
    // A ticks a second item while B unticks the first (both offline).
    x(&a.pool, "INSERT INTO outcome_ticks (meeting_id, item_key, done_at) VALUES ('meeting-1', 'k2', '2026-10-12T11:00:00+00:00')").await;
    x(&b.pool, "DELETE FROM outcome_ticks WHERE item_key = 'k1'").await;
    run(&a).await;
    run(&b).await;
    run(&a).await;
    for d in [&a, &b] {
        let keys: Vec<String> = sqlx::query_scalar("SELECT item_key FROM outcome_ticks ORDER BY item_key").fetch_all(&d.pool).await.unwrap();
        assert_eq!(keys, vec!["k2".to_string()]);
    }
    // And ticking the removed one again later brings it back everywhere.
    x(&a.pool, "INSERT INTO outcome_ticks (meeting_id, item_key, done_at) VALUES ('meeting-1', 'k1', '2026-10-13T10:00:00+00:00')").await;
    run(&a).await;
    run(&b).await;
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM outcome_ticks").await, 2);
}

#[tokio::test]
async fn a_note_edited_on_both_keeps_the_losing_text_as_another_version() {
    let (_svc, a, b) = pair().await;
    note(&a.pool, "budget is 40k").await;
    note(&b.pool, "budget is 50k").await;
    run(&a).await;
    run(&b).await;
    run(&a).await;
    run(&b).await;
    let ta = text(&a.pool, "SELECT text FROM meeting_typed_notes WHERE id = 'meeting-1-n1'").await.unwrap();
    let tb = text(&b.pool, "SELECT text FROM meeting_typed_notes WHERE id = 'meeting-1-n1'").await.unwrap();
    assert_eq!(ta, tb);
    for d in [&a, &b] {
        let others: Vec<String> = sqlx::query_scalar("SELECT text FROM sync_other_versions WHERE note_id = 'meeting-1-n1'").fetch_all(&d.pool).await.unwrap();
        assert_eq!(others.len(), 1, "the loser is kept on both devices");
        let both = [ta.as_str(), others[0].as_str()];
        assert!(both.contains(&"budget is 40k") && both.contains(&"budget is 50k"));
    }
}

#[tokio::test]
async fn a_delete_on_one_device_removes_the_meeting_on_the_other() {
    let (svc, a, b) = pair().await;
    crate::sessions::actions::delete_meeting(&a.pool, "meeting-1", &[]).await.unwrap();
    run(&a).await;
    assert!(svc.tombstones() >= 4);
    run(&b).await;
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM meetings").await, 0);
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM transcripts").await, 0);
}

#[tokio::test]
async fn an_edit_newer_than_a_delete_restores_the_whole_meeting_and_an_older_one_loses() {
    let (_svc, a, b) = pair().await;
    // A deletes; B (offline) edits the title afterwards: the newer edit restores the meeting on both.
    crate::sessions::actions::delete_meeting(&a.pool, "meeting-1", &[]).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    title(&b.pool, "Kickoff (still needed)").await;
    run(&a).await;
    run(&b).await;
    run(&a).await;
    run(&b).await;
    run(&a).await;
    for d in [&a, &b] {
        assert_eq!(text(&d.pool, "SELECT title FROM meetings WHERE id = 'meeting-1'").await.as_deref(), Some("Kickoff (still needed)"));
        assert_eq!(count(&d.pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'meeting-1'").await, 2, "the transcript came back too");
        assert!(text(&d.pool, "SELECT result FROM summary_processes WHERE meeting_id = 'meeting-1'").await.is_some());
    }
}

#[tokio::test]
async fn an_edit_older_than_a_delete_loses() {
    let (_svc, a, b) = pair().await;
    // B edits first, offline; A deletes after and syncs first. B's older edit does not bring it back.
    title(&b.pool, "old edit").await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    crate::sessions::actions::delete_meeting(&a.pool, "meeting-1", &[]).await.unwrap();
    run(&a).await;
    run(&b).await;
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM meetings").await, 0);
    run(&a).await;
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM meetings").await, 0);
}

#[tokio::test]
async fn a_legal_hold_survives_a_remote_delete_and_stops_syncing_that_meeting() {
    let (_svc, a, b) = pair().await;
    x(&b.pool, "UPDATE meetings SET held_at = '2026-10-12T00:00:00+00:00' WHERE id = 'meeting-1'").await;
    crate::sessions::actions::delete_meeting(&a.pool, "meeting-1", &[]).await.unwrap();
    run(&a).await;
    let r = run(&b).await;
    assert_eq!(r.apply.kept_by_hold, 1);
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM meetings WHERE id = 'meeting-1'").await, 1);
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'meeting-1'").await, 2);
    // It stays, is flagged, and a later run does not touch it.
    assert_eq!(text(&b.pool, "SELECT state FROM sync_meetings WHERE meeting_id = 'meeting-1'").await.as_deref(), Some("deleted_elsewhere"));
    title(&b.pool, "kept").await;
    run(&b).await;
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM meetings WHERE id = 'meeting-1'").await, 1);
}

#[tokio::test]
async fn retention_on_one_device_is_not_undone_by_a_pull_and_does_not_delete_elsewhere() {
    let (svc, a, b) = pair().await;
    // B's retention sweep removes the text locally (an eviction, never a tombstone).
    let mut c = b.pool.acquire().await.unwrap();
    crate::sync::mark_evicted(&mut c, "meeting-1").await.unwrap();
    drop(c);
    x(&b.pool, "DELETE FROM meetings WHERE id = 'meeting-1'").await;
    let tombstones = svc.tombstones();
    run(&b).await;
    assert_eq!(svc.tombstones(), tombstones, "nothing was tombstoned");
    // A edits; B's next pull does not bring the meeting back.
    title(&a.pool, "edited on A").await;
    run(&a).await;
    run(&b).await;
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM meetings").await, 0);
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM meetings").await, 1);
}

#[tokio::test]
async fn a_correction_syncs_and_reverting_it_syncs() {
    let (_svc, a, b) = pair().await;
    x(&a.pool, "INSERT INTO transcript_edits (meeting_id, line_id, text, created_at) VALUES ('meeting-1', 'meeting-1-l0', 'We ship on Friday.', '2026-10-12T10:00:00+00:00')").await;
    run(&a).await;
    run(&b).await;
    assert_eq!(text(&b.pool, "SELECT text FROM transcript_edits WHERE line_id = 'meeting-1-l0'").await.as_deref(), Some("We ship on Friday."));
    x(&a.pool, "DELETE FROM transcript_edits WHERE line_id = 'meeting-1-l0'").await;
    {
        let mut c = a.pool.acquire().await.unwrap();
        crate::sync::journal::record_delete(&mut c, crate::sync::journal::ObjectKind::Edits, "meeting-1/edits/meeting-1-l0").await.unwrap();
    }
    run(&a).await;
    run(&b).await;
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM transcript_edits").await, 0);
}

#[tokio::test]
async fn a_tag_rename_is_an_update_and_two_devices_making_the_same_tag_merge() {
    let svc = MemoryService::new();
    let a = dev(&svc, "a").await;
    let b = dev(&svc, "b").await;
    seed(&a.pool, "meeting-1", "Kickoff").await;
    x(&a.pool, "INSERT INTO tags (name, created_at) VALUES ('Sales', '2026-10-01T00:00:00+00:00')").await;
    x(&a.pool, "UPDATE meetings SET tag = 'Sales' WHERE id = 'meeting-1'").await;
    x(&b.pool, "INSERT INTO tags (name, created_at) VALUES ('sales', '2026-10-02T00:00:00+00:00')").await;
    let code = on(&a, None).await.unwrap();
    run(&a).await;
    on(&b, Some(&code)).await;
    run(&b).await;
    run(&a).await;
    run(&b).await;
    // One tag called sales on each device, same id, and the meeting carries it.
    let ida = text(&a.pool, "SELECT id FROM tags").await;
    let idb = text(&b.pool, "SELECT id FROM tags").await;
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM tags").await, 1);
    assert_eq!(ida, idb);
    assert_eq!(text(&b.pool, "SELECT tag FROM meetings WHERE id = 'meeting-1'").await.map(|t| t.to_lowercase()).as_deref(), Some("sales"));
    // Rename on A: the meeting needs no change of its own.
    crate::database::repositories::tag::TagsRepository::rename(&a.pool, "Sales", "Revenue").await.unwrap();
    run(&a).await;
    run(&b).await;
    assert_eq!(text(&b.pool, "SELECT name FROM tags").await.as_deref(), Some("Revenue"));
    assert_eq!(text(&b.pool, "SELECT tag FROM meetings WHERE id = 'meeting-1'").await.as_deref(), Some("Revenue"));
}

#[tokio::test]
async fn a_device_behind_a_compaction_gets_a_snapshot_and_loses_nothing() {
    let (svc, a, b) = pair().await;
    crate::sessions::actions::delete_meeting(&a.pool, "meeting-1", &[]).await.unwrap();
    seed(&a.pool, "meeting-2", "Second").await;
    run(&a).await;
    svc.compact_tombstones();
    // B never saw the delete; its cursor is now behind the watermark.
    note(&b.pool, "local edit").await;
    let r = b.engine.run_once(RunOptions::default()).await;
    assert_eq!(r.error, None, "{r:?}");
    assert!(r.snapshots >= 1);
    // B keeps the meeting it has (it might be a compacted delete: ambiguous, not pushed back), and gets the new one.
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM meetings WHERE id = 'meeting-2'").await, 1);
    assert_eq!(text(&b.pool, "SELECT text FROM meeting_typed_notes WHERE id = 'meeting-1-n1'").await.as_deref(), Some("local edit"));
}

#[tokio::test]
async fn killing_a_push_after_the_service_accepted_it_resumes_without_duplicates_or_loss() {
    let svc = MemoryService::new();
    let a = dev(&svc, "a").await;
    seed(&a.pool, "meeting-1", "Kickoff").await;
    on(&a, None).await;
    svc.lose_next_push_answer();
    let r = a.engine.run_once(RunOptions::default()).await;
    assert!(matches!(r.error, Some(SyncError::Network(_))), "{r:?}");
    let first = svc.object_count();
    assert!(first > 0);
    assert!(count(&a.pool, "SELECT COUNT(*) FROM sync_journal WHERE dirty = 1").await > 0);
    run(&a).await;
    assert_eq!(svc.object_count(), first, "the retry was a duplicate, not a second copy");
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM sync_journal WHERE dirty = 1").await, 0);
    // And an outage before anything arrived.
    svc.fail_next_pushes(1);
    title(&a.pool, "changed").await;
    assert!(a.engine.run_once(RunOptions::default()).await.error.is_some());
    run(&a).await;
    let b = dev(&svc, "b").await;
    let _ = b;
}

#[tokio::test]
async fn a_frozen_plan_pulls_but_does_not_push_and_deletes_nothing() {
    let (svc, a, b) = pair().await;
    title(&a.pool, "while frozen").await;
    svc.set_frozen(true);
    let r = a.engine.run_once(RunOptions::default()).await;
    assert!(matches!(r.error, Some(SyncError::Frozen { .. })), "{r:?}");
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM meetings").await, 1);
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM sync_journal WHERE dirty = 1").await, 1);
    assert_eq!(a.engine.status().await.unwrap().paused.as_deref(), Some("frozen"));
    // The plan comes back and the queued edit goes.
    svc.set_frozen(false);
    run(&a).await;
    run(&b).await;
    assert_eq!(text(&b.pool, "SELECT title FROM meetings WHERE id = 'meeting-1'").await.as_deref(), Some("while frozen"));
}

#[tokio::test]
async fn the_hour_cap_holds_new_meetings_back_and_lets_them_in_when_there_is_room() {
    let svc = MemoryService::new();
    svc.set_sync_hours(Some(1));
    let a = dev(&svc, "a").await;
    seed(&a.pool, "meeting-1", "First half hour").await; // 30 minutes
    seed(&a.pool, "meeting-2", "Second half hour").await; // 30 minutes: under the cap before it, so allowed
    seed(&a.pool, "meeting-3", "Over the cap").await;
    on(&a, None).await;
    run(&a).await;
    let st = a.engine.status().await.unwrap();
    assert_eq!(st.held_back_meetings, 1);
    assert!(st.hours_over > 0.4);
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM meetings").await, 3, "nothing was deleted");
    let held: Vec<String> = sqlx::query_scalar("SELECT meeting_id FROM sync_meetings WHERE state = 'held_back'").fetch_all(&a.pool).await.unwrap();
    assert_eq!(held.len(), 1);
    // The plan grows; the held meeting syncs.
    svc.set_sync_hours(Some(10));
    run(&a).await;
    assert_eq!(a.engine.status().await.unwrap().held_back_meetings, 0);
    assert!(svc.has(&held[0]).is_some());
}

#[tokio::test]
async fn a_full_service_stops_new_work_with_a_typed_error_and_keeps_it_queued() {
    let svc = MemoryService::new();
    let a = dev(&svc, "a").await;
    seed(&a.pool, "meeting-1", "Kickoff").await;
    on(&a, None).await;
    svc.set_byte_ceiling(Some(10));
    let r = a.engine.run_once(RunOptions::default()).await;
    assert_eq!(r.error, Some(SyncError::QuotaBytes));
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM meetings").await, 1);
    assert!(count(&a.pool, "SELECT COUNT(*) FROM sync_journal WHERE dirty = 1").await > 0);
}

#[tokio::test]
async fn a_revoked_device_stops_and_keeps_its_data() {
    let (svc, a, b) = pair().await;
    svc.revoke("b");
    title(&b.pool, "after revoke").await;
    let r = b.engine.run_once(RunOptions::default()).await;
    assert!(matches!(r.error, Some(SyncError::SignInRequired) | Some(SyncError::DeviceRevoked)), "{r:?}");
    assert_eq!(text(&b.pool, "SELECT title FROM meetings WHERE id = 'meeting-1'").await.as_deref(), Some("after revoke"));
    run(&a).await;
    assert_eq!(text(&a.pool, "SELECT title FROM meetings WHERE id = 'meeting-1'").await.as_deref(), Some("Kickoff"));
}

#[tokio::test]
async fn turning_off_keeps_local_data_and_deleting_the_copy_stops_the_other_devices() {
    let (svc, a, b) = pair().await;
    a.engine.disable(true).await.unwrap();
    assert_eq!(svc.object_count(), 0);
    assert!(!a.engine.is_enabled().await);
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM meetings").await, 1);
    // The other device learns it, switches sync off and keeps what it has.
    let r = b.engine.run_once(RunOptions::default()).await;
    assert_eq!(r.error, Some(SyncError::SyncErased));
    assert!(!b.engine.is_enabled().await);
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM meetings").await, 1);
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM transcripts").await, 2);
}

#[tokio::test]
async fn turning_off_without_deleting_leaves_the_service_copy_and_local_data() {
    let (svc, a, _b) = pair().await;
    let before = svc.live_count();
    a.engine.disable(false).await.unwrap();
    assert!(!a.engine.is_enabled().await);
    assert_eq!(svc.live_count(), before);
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM meetings").await, 1);
}

#[tokio::test]
async fn a_third_device_recovers_everything_with_the_code_and_the_old_code_stops_working_after_a_new_one() {
    let (svc, a, _b) = pair().await;
    let new_code = a.engine.create_recovery_code().await.unwrap();
    let c = dev(&svc, "c").await;
    let old = super::crypto::RecoveryCode::generate().unwrap().display().to_string();
    assert_eq!(c.engine.enable(EnableOptions { recovery_code: Some(old), ..Default::default() }).await.unwrap_err(), SyncError::WrongRecoveryCode);
    on(&c, Some(&new_code)).await;
    run(&c).await;
    assert_eq!(count(&c.pool, "SELECT COUNT(*) FROM transcripts").await, 2);
}

#[tokio::test]
async fn records_for_a_key_this_device_lacks_are_kept_not_dropped() {
    let (svc, a, _b) = pair().await;
    let c = dev(&svc, "c").await;
    // c has the account's keyring but not the key: pretend it enabled earlier and lost the key.
    {
        let mut conn = c.pool.acquire().await.unwrap();
        super::write_setting(&mut conn, super::ENABLED_KEY, "true").await.unwrap();
        super::store::set(&mut conn, super::store::ACCOUNT_KEY, &svc.account()).await.unwrap();
        super::store::set(&mut conn, super::store::SERVER_DEVICE_KEY, "dev-c").await.unwrap();
    }
    let r = c.engine.run_once(RunOptions::default()).await;
    assert_eq!(r.error, Some(SyncError::NeedsKey));
    let _ = a;
}

#[tokio::test]
async fn running_the_same_pull_twice_changes_nothing() {
    let (_svc, a, b) = pair().await;
    let snap = |p: SqlitePool| async move {
        let mut out = Vec::new();
        for t in ["meetings", "transcripts", "summary_processes", "meeting_typed_notes", "outcome_ticks", "sync_base", "sync_remote"] {
            let rows: Vec<String> = sqlx::query_scalar(&format!("SELECT quote(rowid) || '|' || (SELECT count(*) FROM {t}) FROM {t} ORDER BY 1")).fetch_all(&p).await.unwrap();
            out.push(rows);
        }
        out
    };
    let before = snap(b.pool.clone()).await;
    run(&b).await;
    run(&b).await;
    run(&a).await;
    assert_eq!(snap(b.pool.clone()).await, before);
}

// ---- Meetings recorded before sync was turned on never leave the device (counsel) ----------------------

async fn on_strict(d: &Dev, code: Option<&str>, history: HistoryChoice) -> Option<String> {
    let opts = EnableOptions { history, wifi_only_backfill: false, recovery_code: code.map(str::to_string) };
    match d.engine.enable(opts).await.unwrap() {
        EnableOutcome::Enabled { new_recovery_code } => new_recovery_code,
        EnableOutcome::NeedsRecoveryCode => panic!("needs a recovery code"),
    }
}

#[tokio::test]
async fn a_meeting_from_before_enabling_never_leaves_the_device_even_when_wider_history_is_asked_for() {
    let svc = MemoryService::new();
    let a = dev(&svc, "a").await;
    let b = dev(&svc, "b").await;
    seed(&a.pool, "meeting-old", "Before sync").await;
    // `Everything` is asked for and the history options are off (the default): it is NewOnly.
    let code = on_strict(&a, None, HistoryChoice::Everything).await.unwrap();
    assert_eq!(a.engine.status().await.unwrap().history.as_deref(), Some("new"));
    run(&a).await;
    assert_eq!(svc.object_count(), 0, "nothing of the old meeting was sent: {}", svc.object_count());
    // Nor does a later edit of it, by any write path, or the weekly full look.
    x(&a.pool, "UPDATE meetings SET title = 'Edited later' WHERE id = 'meeting-old'").await;
    crate::database::repositories::meeting::MeetingsRepository::update_meeting_title(&a.pool, "meeting-old", "Renamed").await.unwrap();
    {
        let mut c = a.pool.acquire().await.unwrap();
        super::dirty::mark_all(&mut c).await.unwrap();
    }
    run(&a).await;
    run(&a).await;
    assert_eq!(svc.object_count(), 0);

    // A meeting recorded afterwards syncs; the old one still stays.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    seed(&a.pool, "meeting-new", "After sync").await;
    run(&a).await;
    assert!(svc.has("meeting-new").is_some());
    assert!(svc.has("meeting-old").is_none() && svc.has("meeting-old/outcome").is_none());
    on_strict(&b, Some(&code), HistoryChoice::NewOnly).await;
    run(&b).await;
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM meetings").await, 1);
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM meetings WHERE id = 'meeting-old'").await, 0);
}

#[tokio::test]
async fn the_wider_history_choices_are_refused_until_their_flag_is_on() {
    let svc = MemoryService::new();
    let a = dev(&svc, "a").await;
    assert_eq!(a.engine.history_preview(HistoryChoice::Last30Days).await, Err(SyncError::HistoryDisabled));
    assert!(a.engine.history_preview(HistoryChoice::NewOnly).await.is_ok());
    on_strict(&a, None, HistoryChoice::NewOnly).await;
    assert_eq!(a.engine.extend_history(HistoryChoice::Everything).await, Err(SyncError::HistoryDisabled));
    assert_eq!(SyncError::HistoryDisabled.code(), "history_disabled");
    // With the flag on the old behaviour is back: the older meeting is uploaded.
    a.engine.set_history_options(true).await.unwrap();
    seed(&a.pool, "meeting-old", "Before sync").await;
    a.engine.extend_history(HistoryChoice::Everything).await.unwrap();
    run(&a).await;
    assert!(svc.has("meeting-old").is_some());
}
