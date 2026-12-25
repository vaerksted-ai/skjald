//! The proof that the journal wiring is dormant, and exact when sync is on.
//!
//! Every write path that now calls into `sync::journal` is run twice on a seeded database:
//!
//! - **sync off** (the only state the shipped app has): the rows of EVERY table afterwards must be
//!   what the path produced before this change. Deletes are compared with a second database on which
//!   the old statements were run as plain SQL; the others by which tables changed, plus the sync
//!   tables and `app_settings` being untouched (no journal row, no device id, no clock).
//! - **sync on** (a test-only switch): the journal holds exactly the expected rows.
//!
//! Timestamps the paths stamp with `Utc::now()` are masked in the snapshot; the seed uses fixed ones.

use super::enable_for_test;
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::quote::{NewQuote, QuotesRepository};
use crate::database::repositories::tag::TagsRepository;
use crate::database::repositories::transcript_edit::TranscriptEditsRepository;
use crate::settings::privacy::erasure::{delete_session_rows, run_erasure, ErasureMode};
use crate::test_support::test_pool;
use sqlx::SqlitePool;
use std::collections::{BTreeMap, BTreeSet};

type Snapshot = BTreeMap<String, Vec<String>>;

const MASKED: [&str; 5] = ["updated_at", "created_at", "done_at", "opened_at", "applied_at"];

/// Every table's rows as text (SQLite's `quote()` of each column), minus the migration ledger.
async fn snapshot(pool: &SqlitePool) -> Snapshot {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != '_sqlx_migrations'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut out = Snapshot::new();
    for table in tables {
        let cols: Vec<String> = sqlx::query_scalar(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .fetch_all(pool)
            .await
            .unwrap();
        let exprs: Vec<String> = cols
            .iter()
            .map(|c| if MASKED.contains(&c.as_str()) { "'~'".to_string() } else { format!("quote(\"{c}\")") })
            .collect();
        let sql = format!("SELECT {} FROM \"{table}\" ORDER BY 1", exprs.join(" || '|' || "));
        out.insert(table.clone(), sqlx::query_scalar(&sql).fetch_all(pool).await.unwrap());
    }
    out
}

fn changed(before: &Snapshot, after: &Snapshot) -> BTreeSet<String> {
    before.keys().filter(|k| before[*k] != after[*k]).cloned().collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

/// Nothing sync-related changed: no journal rows, no device id, no clock, no switch.
fn assert_dormant(before: &Snapshot, after: &Snapshot) {
    assert_eq!(before["sync_journal"], after["sync_journal"]);
    assert!(after["sync_journal"].is_empty());
    assert_eq!(before["app_settings"], after["app_settings"]);
}

async fn x(pool: &SqlitePool, sql: &str) {
    sqlx::query(sql).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// A meeting with a transcript, a correction, a quote, a typed note, notes, an outcome with an
/// action, a tick, a tag and a second, untouched meeting.
async fn seed(pool: &SqlitePool) {
    let at = "'2026-10-01T10:00:00+00:00'";
    x(pool, &format!("INSERT INTO tags (name, created_at) VALUES ('Sales', {at})")).await;
    x(pool, &format!("INSERT INTO meetings (id, title, created_at, updated_at, started_at, tag) VALUES ('m1', 'Kickoff', {at}, {at}, {at}, 'Sales')")).await;
    x(pool, &format!("INSERT INTO meetings (id, title, created_at, updated_at, started_at) VALUES ('m2', 'Other', {at}, {at}, {at})")).await;
    x(pool, &format!("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('s1', 'Maja Bergman', {at}, {at}), ('s2', 'Tom', {at}, {at})")).await;
    for (id, text, speaker, t) in [("l1", "Maja Bergman said ship it", "s1", 1.0), ("l2", "Lock the scope", "s2", 4.0)] {
        x(pool, &format!(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, speaker_id) VALUES ('{id}', 'm1', '{text}', '00:00', {t}, '{speaker}')"
        )).await;
    }
    x(pool, "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time) VALUES ('o1', 'm2', 'Elsewhere', '00:00', 1.0)").await;
    x(pool, &format!("INSERT INTO transcript_edits (meeting_id, line_id, text, created_at) VALUES ('m1', 'l2', 'Lock the scope.', {at})")).await;
    x(pool, &format!("INSERT INTO quotes (id, meeting_id, line_id, start_seconds, end_seconds, text, created_at) VALUES ('q1', 'm1', 'l1', 1, 2, 'ship it', {at})")).await;
    x(pool, &format!("INSERT INTO meeting_typed_notes (id, meeting_id, t, text, created_at) VALUES ('n1', 'm1', 3.0, 'remember', {at})")).await;
    x(pool, &format!("INSERT INTO meeting_notes (meeting_id, notes_markdown, created_at, updated_at) VALUES ('m1', 'hi', {at}, {at})")).await;
    let outcome = serde_json::json!({ "markdown": "## Actions\n- Ship it\n" }).to_string().replace('\'', "''");
    x(pool, &format!("INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES ('m1', 'completed', {at}, {at}, '{outcome}')")).await;
    x(pool, &format!("INSERT INTO outcome_ticks (meeting_id, item_key, done_at) VALUES ('m1', 'aaaa', {at})")).await;
}

/// The statements the delete paths ran before the journal existed.
const OLD_DELETE_MEETING: [&str; 5] = [
    "DELETE FROM transcript_chunks WHERE meeting_id = 'm1'",
    "DELETE FROM outcome_ticks WHERE meeting_id = 'm1'",
    "DELETE FROM summary_processes WHERE meeting_id = 'm1'",
    "DELETE FROM transcripts WHERE meeting_id = 'm1'",
    "DELETE FROM webhook_deliveries WHERE meeting_id = 'm1'",
];

async fn old_delete_meeting(pool: &SqlitePool) {
    for sql in OLD_DELETE_MEETING {
        x(pool, sql).await;
    }
    x(pool, "DELETE FROM meetings WHERE id = 'm1'").await;
}

async fn journal(pool: &SqlitePool) -> Vec<(String, String, String)> {
    sqlx::query_as("SELECT kind, object_id, op FROM sync_journal ORDER BY kind, object_id")
        .fetch_all(pool)
        .await
        .unwrap()
}

fn rows(items: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    items.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).collect()
}

// ---- A person deletes a session ---------------------------------------------------------------

#[tokio::test]
async fn off_delete_meeting_leaves_exactly_the_rows_the_old_statements_left() {
    let (pool, reference) = (test_pool().await, test_pool().await);
    seed(&pool).await;
    seed(&reference).await;
    let before = snapshot(&pool).await;

    assert!(MeetingsRepository::delete_meeting(&pool, "m1").await.unwrap());
    old_delete_meeting(&reference).await;

    let after = snapshot(&pool).await;
    assert_eq!(after, snapshot(&reference).await, "every table, row for row");
    assert_dormant(&before, &after);
    assert!(after["meetings"].iter().all(|r| !r.contains("'m1'")));
    assert_eq!(after["meetings"].len(), 1, "the other session is untouched");
}

#[tokio::test]
async fn off_the_session_level_delete_is_the_same() {
    let (pool, reference) = (test_pool().await, test_pool().await);
    seed(&pool).await;
    seed(&reference).await;
    crate::sessions::actions::delete_meeting(&pool, "m1", &[]).await.unwrap();
    old_delete_meeting(&reference).await;
    assert_eq!(snapshot(&pool).await, snapshot(&reference).await);
}

#[tokio::test]
async fn on_delete_meeting_tombstones_the_meeting_and_everything_under_it() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    assert!(MeetingsRepository::delete_meeting(&pool, "m1").await.unwrap());
    assert_eq!(
        journal(&pool).await,
        rows(&[
            ("edits", "m1/edits/l2", "delete"),
            ("gaps", "m1/gaps", "delete"),
            ("lines", "m1/lines/0", "delete"),
            ("markers", "m1/markers", "delete"),
            ("meeting", "m1", "delete"),
            ("notes", "m1/notes", "delete"),
            ("outcome", "m1/outcome", "delete"),
            ("quotes", "m1/quote/q1", "delete"),
            ("ticks", "m1/ticks", "delete"),
            ("typed", "m1/typed/n1", "delete"),
        ])
    );
    // Sync on still hard-deletes the rows (the tombstone lives in the journal), as today.
    let snap = snapshot(&pool).await;
    assert_eq!(snap["meetings"].len(), 1);
    assert!(snap["transcripts"].iter().all(|r| !r.contains("'m1'")));
}

#[tokio::test]
async fn on_deleting_a_missing_meeting_records_nothing() {
    let pool = test_pool().await;
    enable_for_test(&pool).await;
    assert!(!MeetingsRepository::delete_meeting(&pool, "nope").await.unwrap());
    assert!(journal(&pool).await.is_empty());
}

// ---- Titles -----------------------------------------------------------------------------------

#[tokio::test]
async fn off_renaming_changes_only_the_meeting_row() {
    for by_name in [false, true] {
        let pool = test_pool().await;
        seed(&pool).await;
        let before = snapshot(&pool).await;
        let ok = if by_name {
            MeetingsRepository::update_meeting_name(&pool, "m1", "New").await
        } else {
            MeetingsRepository::update_meeting_title(&pool, "m1", "New").await
        };
        assert!(ok.unwrap());
        let after = snapshot(&pool).await;
        assert_eq!(changed(&before, &after), set(&["meetings"]));
        assert_dormant(&before, &after);
        assert!(after["meetings"].iter().any(|r| r.contains("'New'")));
    }
}

#[tokio::test]
async fn on_renaming_journals_the_meeting_and_a_miss_journals_nothing() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    assert!(!MeetingsRepository::update_meeting_title(&pool, "nope", "x").await.unwrap());
    assert!(journal(&pool).await.is_empty());
    MeetingsRepository::update_meeting_title(&pool, "m1", "New").await.unwrap();
    MeetingsRepository::update_meeting_name(&pool, "m1", "Newer").await.unwrap();
    assert_eq!(journal(&pool).await, rows(&[("meeting", "m1", "upsert")]));
}

// ---- Ticks ------------------------------------------------------------------------------------

#[tokio::test]
async fn off_ticking_and_unticking_change_only_the_ticks() {
    let pool = test_pool().await;
    seed(&pool).await;
    let before = snapshot(&pool).await;
    crate::sessions::ticks::set_tick(&pool, "m1", "bbbb", true).await.unwrap();
    crate::sessions::ticks::set_tick(&pool, "m1", "bbbb", true).await.unwrap();
    let ticked = snapshot(&pool).await;
    assert_eq!(changed(&before, &ticked), set(&["outcome_ticks"]));
    assert_eq!(ticked["outcome_ticks"].len(), 2);
    crate::sessions::ticks::set_tick(&pool, "m1", "bbbb", false).await.unwrap();
    crate::sessions::ticks::set_tick(&pool, "m1", "never-there", false).await.unwrap();
    let after = snapshot(&pool).await;
    assert_eq!(after["outcome_ticks"], before["outcome_ticks"].iter().map(|r| r.clone()).collect::<Vec<_>>());
    assert_dormant(&before, &after);
}

#[tokio::test]
async fn off_a_tick_on_a_missing_session_fails_as_before() {
    let pool = test_pool().await;
    let err = crate::sessions::ticks::set_tick(&pool, "nope", "k", true).await.unwrap_err();
    assert_eq!(err, "Session not found");
}

#[tokio::test]
async fn on_ticks_are_one_object_per_meeting() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    crate::sessions::ticks::set_tick(&pool, "m1", "bbbb", true).await.unwrap();
    crate::sessions::ticks::set_tick(&pool, "m1", "bbbb", false).await.unwrap();
    assert_eq!(journal(&pool).await, rows(&[("ticks", "m1/ticks", "upsert")]));
    // A failed tick (no such session) leaves no journal row for it.
    assert!(crate::sessions::ticks::set_tick(&pool, "nope", "k", true).await.is_err());
    assert_eq!(journal(&pool).await.len(), 1);
}

// ---- Tags -------------------------------------------------------------------------------------

#[tokio::test]
async fn off_tag_operations_change_what_they_changed_before() {
    let pool = test_pool().await;
    seed(&pool).await;
    let before = snapshot(&pool).await;

    TagsRepository::ensure(&pool, "Support").await.unwrap();
    TagsRepository::ensure(&pool, "support").await.unwrap();
    let s1 = snapshot(&pool).await;
    assert_eq!(changed(&before, &s1), set(&["tags"]));
    assert_eq!(s1["tags"].len(), 2);

    TagsRepository::set_meeting_tag(&pool, "m2", Some("Support")).await.unwrap();
    let s2 = snapshot(&pool).await;
    assert_eq!(changed(&s1, &s2), set(&["meetings"]));

    TagsRepository::rename(&pool, "Sales", "Revenue").await.unwrap();
    let s3 = snapshot(&pool).await;
    assert_eq!(changed(&s2, &s3), set(&["tags", "meetings"]));
    assert!(s3["meetings"].iter().any(|r| r.contains("'Revenue'")), "the rename still cascades");

    assert!(TagsRepository::delete(&pool, "Revenue").await.unwrap());
    assert!(!TagsRepository::delete(&pool, "Revenue").await.unwrap());
    let s4 = snapshot(&pool).await;
    assert!(s4["meetings"].iter().all(|r| !r.contains("'Revenue'")), "the foreign key still untags");
    assert_dormant(&before, &s4);

    TagsRepository::set_meeting_tag(&pool, "m2", None).await.unwrap();
    assert!(TagsRepository::set_meeting_tag(&pool, "nope", None).await.is_err());
    assert_dormant(&before, &snapshot(&pool).await);
}

#[tokio::test]
async fn on_tag_operations_journal_the_tag_and_the_meetings_it_touches() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;

    TagsRepository::ensure(&pool, "Sales").await.unwrap();
    assert!(journal(&pool).await.is_empty(), "an existing tag is not a change");
    TagsRepository::ensure(&pool, "Support").await.unwrap();
    // A tag has a stable id once sync is on, and the journal names it by that id.
    let support: String = sqlx::query_scalar("SELECT id FROM tags WHERE name = 'Support'").fetch_one(&pool).await.unwrap();
    assert!(support.starts_with("tag-"));
    assert_eq!(journal(&pool).await, rows(&[("tag", support.as_str(), "upsert")]));

    TagsRepository::set_meeting_tag(&pool, "m2", Some("Support")).await.unwrap();
    // A rename is an update of the same object (no delete, no new id), and the meetings that carry
    // the tag refer to it by id, so they did not change.
    sqlx::query("DELETE FROM sync_journal").execute(&pool).await.unwrap();
    TagsRepository::rename(&pool, "Sales", "Revenue").await.unwrap();
    let revenue: String = sqlx::query_scalar("SELECT id FROM tags WHERE name = 'Revenue'").fetch_one(&pool).await.unwrap();
    assert_eq!(journal(&pool).await, rows(&[("tag", revenue.as_str(), "upsert")]));
    assert_eq!(sqlx::query_scalar::<_, String>("SELECT id FROM tags WHERE name = 'Revenue'").fetch_one(&pool).await.unwrap(), revenue);

    // Deleting a tag tombstones it and journals the meetings it untags.
    sqlx::query("DELETE FROM sync_journal").execute(&pool).await.unwrap();
    assert!(TagsRepository::delete(&pool, "Support").await.unwrap());
    assert_eq!(journal(&pool).await, rows(&[("meeting", "m2", "upsert"), ("tag", support.as_str(), "delete")]));
}

// ---- Corrections and quotes -------------------------------------------------------------------

#[tokio::test]
async fn off_corrections_change_only_the_edit_overlay() {
    let pool = test_pool().await;
    seed(&pool).await;
    let before = snapshot(&pool).await;
    TranscriptEditsRepository::set(&pool, "m1", "l1", Some("Maja said ship it"), None).await.unwrap();
    let s1 = snapshot(&pool).await;
    assert_eq!(changed(&before, &s1), set(&["transcript_edits"]));
    TranscriptEditsRepository::set(&pool, "m1", "l1", Some("Maja Bergman said ship it"), None).await.unwrap(); // back to the original
    TranscriptEditsRepository::set(&pool, "m1", "l2", Some(""), None).await.unwrap(); // clears the old correction
    let after = snapshot(&pool).await;
    assert_eq!(after["transcript_edits"], Vec::<String>::new());
    assert_dormant(&before, &after);
    assert!(TranscriptEditsRepository::set(&pool, "m1", "nope", Some("x"), None).await.is_err());
}

#[tokio::test]
async fn on_corrections_and_reverts_are_journaled_per_line() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    TranscriptEditsRepository::set(&pool, "m1", "l1", Some("Maja said ship it"), None).await.unwrap();
    assert_eq!(journal(&pool).await, rows(&[("edits", "m1/edits/l1", "upsert")]));
    TranscriptEditsRepository::set(&pool, "m1", "l1", Some("Maja Bergman said ship it"), None).await.unwrap();
    TranscriptEditsRepository::set(&pool, "m1", "l2", Some(""), None).await.unwrap();
    assert_eq!(journal(&pool).await, rows(&[("edits", "m1/edits/l1", "delete"), ("edits", "m1/edits/l2", "delete")]));
    // Reverting a line that has no correction is not a change.
    sqlx::query("DELETE FROM sync_journal").execute(&pool).await.unwrap();
    TranscriptEditsRepository::set(&pool, "m1", "l1", Some(""), None).await.unwrap();
    assert!(journal(&pool).await.is_empty());
}

fn new_quote() -> NewQuote {
    NewQuote { meeting_id: "m1".into(), line_id: Some("l2".into()), start_seconds: 4.0, end_seconds: 5.0, speaker_name: None, text: "Lock the scope".into() }
}

#[tokio::test]
async fn off_quotes_change_only_the_quotes() {
    let pool = test_pool().await;
    seed(&pool).await;
    let before = snapshot(&pool).await;
    let q = QuotesRepository::create(&pool, new_quote()).await.unwrap();
    let s1 = snapshot(&pool).await;
    assert_eq!(changed(&before, &s1), set(&["quotes"]));
    assert!(QuotesRepository::delete(&pool, &q.id).await.unwrap());
    assert!(!QuotesRepository::delete(&pool, &q.id).await.unwrap());
    let after = snapshot(&pool).await;
    assert_eq!(after, before);
}

#[tokio::test]
async fn on_quotes_are_journaled_on_create_and_delete() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    let q = QuotesRepository::create(&pool, new_quote()).await.unwrap();
    let id = format!("m1/quote/{}", q.id);
    assert_eq!(journal(&pool).await, rows(&[("quotes", &id, "upsert")]));
    QuotesRepository::delete(&pool, &q.id).await.unwrap();
    assert_eq!(journal(&pool).await, rows(&[("quotes", &id, "delete")]));
    sqlx::query("DELETE FROM sync_journal").execute(&pool).await.unwrap();
    assert!(!QuotesRepository::delete(&pool, "quote-missing").await.unwrap());
    assert!(journal(&pool).await.is_empty());
}

// ---- Erasure, wipe -----------------------------------------------------------------------------

#[tokio::test]
async fn off_delete_session_rows_is_the_old_delete_plus_what_the_function_always_removed() {
    let (pool, reference) = (test_pool().await, test_pool().await);
    seed(&pool).await;
    seed(&reference).await;
    let before = snapshot(&pool).await;
    let mut conn = pool.acquire().await.unwrap();
    delete_session_rows(&mut conn, "m1").await.unwrap();
    drop(conn);
    for table in [
        "outcome_ticks", "quotes", "transcript_edits", "transcript_chunks", "summary_processes", "transcripts",
        "meeting_notes", "meeting_typed_notes", "meeting_markers", "meeting_gaps", "meeting_consent", "meeting_erasures",
    ] {
        x(&reference, &format!("DELETE FROM {table} WHERE meeting_id = 'm1'")).await;
    }
    x(&reference, "DELETE FROM webhook_deliveries WHERE meeting_id = 'm1'").await;
    x(&reference, "DELETE FROM meetings WHERE id = 'm1'").await;
    let after = snapshot(&pool).await;
    assert_eq!(after, snapshot(&reference).await);
    assert_dormant(&before, &after);
}

#[tokio::test]
async fn on_delete_session_rows_and_wipe_tombstone_the_session() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    let report = crate::settings::privacy::wipe::wipe(&pool, &[], |_, _| {}).await.unwrap();
    assert_eq!(report.sessions_deleted, 2);
    let j = journal(&pool).await;
    assert!(j.contains(&("meeting".into(), "m1".into(), "delete".into())));
    assert!(j.contains(&("meeting".into(), "m2".into(), "delete".into())));
    assert!(j.contains(&("quotes".into(), "m1/quote/q1".into(), "delete".into())));
    assert!(j.iter().all(|(_, _, op)| op == "delete"));
}

#[tokio::test]
async fn off_a_wipe_leaves_what_it_always_left() {
    let (pool, reference) = (test_pool().await, test_pool().await);
    seed(&pool).await;
    seed(&reference).await;
    crate::settings::privacy::wipe::wipe(&pool, &[], |_, _| {}).await.unwrap();
    // The old wipe: each session through delete_session_rows' statements, then the vocabulary and voices.
    for id in ["m1", "m2"] {
        for table in [
            "outcome_ticks", "quotes", "transcript_edits", "transcript_chunks", "summary_processes", "transcripts",
            "meeting_notes", "meeting_typed_notes", "meeting_markers", "meeting_gaps", "meeting_consent", "meeting_erasures",
        ] {
            x(&reference, &format!("DELETE FROM {table} WHERE meeting_id = '{id}'")).await;
        }
        x(&reference, &format!("DELETE FROM webhook_deliveries WHERE meeting_id = '{id}'")).await;
        x(&reference, &format!("DELETE FROM meetings WHERE id = '{id}'")).await;
    }
    let after = snapshot(&pool).await;
    let reference_after = snapshot(&reference).await;
    for table in ["meetings", "transcripts", "quotes", "transcript_edits", "summary_processes", "outcome_ticks", "meeting_notes", "meeting_typed_notes", "tags", "sync_journal", "app_settings"] {
        assert_eq!(after[table], reference_after[table], "{table}");
    }
}

#[tokio::test]
async fn off_an_erasure_changes_what_it_changed_before_and_nothing_else() {
    for mode in [ErasureMode::RemoveLines, ErasureMode::Replace, ErasureMode::DeleteSessions] {
        let pool = test_pool().await;
        seed(&pool).await;
        let before = snapshot(&pool).await;
        run_erasure(&pool, &[], "Maja Bergman", mode, |_, _| {}).await.unwrap();
        let after = snapshot(&pool).await;
        assert_dormant(&before, &after);
        match mode {
            ErasureMode::RemoveLines => assert!(after["transcripts"].iter().all(|r| !r.contains("'l1'"))),
            ErasureMode::DeleteSessions => assert!(after["meetings"].iter().all(|r| !r.contains("'m1'"))),
            ErasureMode::Replace => assert!(after["transcripts"].iter().all(|r| !r.contains("Maja Bergman"))),
        }
    }
}

#[tokio::test]
async fn on_erasing_lines_tombstones_their_edits_and_quotes_and_rewrites_the_text() {
    let pool = test_pool().await;
    seed(&pool).await;
    x(&pool, "INSERT INTO transcript_edits (meeting_id, line_id, text, created_at) VALUES ('m1', 'l1', 'Maja said ship it', 'now')").await;
    enable_for_test(&pool).await;
    run_erasure(&pool, &[], "Maja Bergman", ErasureMode::RemoveLines, |_, _| {}).await.unwrap();
    let j = journal(&pool).await;
    for expected in [
        ("edits", "m1/edits/l1", "delete"),
        ("quotes", "m1/quote/q1", "delete"),
        ("outcome", "m1/outcome", "upsert"),
        ("lines", "m1/lines/0", "upsert"),
        ("edits", "m1/edits/l2", "upsert"),
        ("typed", "m1/typed/n1", "upsert"),
    ] {
        assert!(j.contains(&(expected.0.into(), expected.1.into(), expected.2.into())), "missing {expected:?} in {j:?}");
    }
    assert!(j.iter().all(|(_, id, _)| id.starts_with("m1")), "the other session is not touched: {j:?}");
}

#[tokio::test]
async fn on_erasing_whole_sessions_tombstones_them() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    run_erasure(&pool, &[], "Maja Bergman", ErasureMode::DeleteSessions, |_, _| {}).await.unwrap();
    let j = journal(&pool).await;
    assert!(j.contains(&("meeting".into(), "m1".into(), "delete".into())));
    assert!(!j.iter().any(|(_, id, _)| id.starts_with("m2")));
}

// ---- Retention and holds: deliberately local --------------------------------------------------

#[tokio::test]
async fn a_retention_sweep_never_writes_a_tombstone_even_when_sync_is_on() {
    for on in [false, true] {
        let pool = test_pool().await;
        seed(&pool).await;
        x(&pool, "UPDATE meetings SET started_at = '2020-01-01T00:00:00+00:00'").await;
        crate::settings::kv::set_setting(&pool, "retention_text", "30d").await.unwrap();
        if on {
            enable_for_test(&pool).await;
        }
        let before = snapshot(&pool).await;
        let report = crate::settings::retention::sweep(&pool, chrono::Utc::now(), &[]).await.unwrap();
        let after = snapshot(&pool).await;
        assert_eq!(report.sessions_deleted, 2, "today's behaviour: the sweep hard-deletes");
        assert!(after["meetings"].is_empty());
        assert_eq!(before["sync_journal"], after["sync_journal"], "no tombstone");
        assert!(after["sync_journal"].is_empty());
        if on {
            // ...but with sync on the sweep is an eviction: remembered, so a pull never brings it back.
            assert_eq!(after["sync_meetings"].len(), 2);
            assert!(after["sync_meetings"].iter().all(|r| r.contains("'evicted'")));
        } else {
            assert!(after["sync_meetings"].is_empty(), "sync off: the sweep leaves no trace");
            assert_dormant(&before, &after);
        }
    }
}

#[tokio::test]
async fn a_hold_is_local_and_journals_nothing_even_when_sync_is_on() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    crate::settings::retention::set_hold(&pool, "m1", true).await.unwrap();
    crate::settings::retention::set_hold(&pool, "m1", false).await.unwrap();
    assert!(journal(&pool).await.is_empty());
}

// ---- Outcome, title, notes, speakers, import: the create and update paths ---------------------------

#[tokio::test]
async fn off_notes_outcome_and_speaker_names_change_only_their_own_tables() {
    use crate::database::repositories::recording_extras::RecordingExtrasRepository;
    use crate::database::repositories::speaker::SpeakersRepository;
    use crate::database::repositories::summary::SummaryProcessesRepository;
    let pool = test_pool().await;
    seed(&pool).await;
    let before = snapshot(&pool).await;

    RecordingExtrasRepository::add_note(&pool, "m1", "later").await.unwrap();
    assert!(RecordingExtrasRepository::edit_note(&pool, "n1", "edited").await.unwrap());
    assert!(!RecordingExtrasRepository::edit_note(&pool, "nope", "x").await.unwrap());
    let s1 = snapshot(&pool).await;
    assert_eq!(changed(&before, &s1), set(&["meeting_typed_notes"]));
    assert_dormant(&before, &s1);

    SummaryProcessesRepository::update_meeting_summary(&pool, "m1", &serde_json::json!({ "markdown": "## Actions\n- New\n" })).await.unwrap();
    let s2 = snapshot(&pool).await;
    assert_eq!(changed(&s1, &s2), set(&["summary_processes"]));
    assert_dormant(&before, &s2);

    assert!(SpeakersRepository::rename_speaker(&pool, "s1", "Maja B.").await.unwrap());
    let s3 = snapshot(&pool).await;
    assert_eq!(changed(&s2, &s3), set(&["speakers"]));
    assert_dormant(&before, &s3);
}

#[tokio::test]
async fn on_notes_outcome_and_speaker_names_are_journaled() {
    use crate::database::repositories::recording_extras::RecordingExtrasRepository;
    use crate::database::repositories::speaker::SpeakersRepository;
    use crate::database::repositories::summary::SummaryProcessesRepository;
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;

    assert!(RecordingExtrasRepository::edit_note(&pool, "n1", "edited").await.unwrap());
    assert!(!RecordingExtrasRepository::edit_note(&pool, "nope", "x").await.unwrap());
    assert_eq!(journal(&pool).await, rows(&[("typed", "m1/typed/n1", "upsert")]));
    let note = RecordingExtrasRepository::add_note(&pool, "m1", "later").await.unwrap();
    assert_eq!(note.text, "later");
    assert_eq!(journal(&pool).await.len(), 2);

    sqlx::query("DELETE FROM sync_journal").execute(&pool).await.unwrap();
    SummaryProcessesRepository::update_meeting_summary(&pool, "m1", &serde_json::json!({ "markdown": "## Actions\n- New\n" })).await.unwrap();
    assert_eq!(journal(&pool).await, rows(&[("outcome", "m1/outcome", "upsert")]));

    // Naming a voice changes the text of the lines it spoke and of the corrections that name it.
    sqlx::query("DELETE FROM sync_journal").execute(&pool).await.unwrap();
    assert!(SpeakersRepository::rename_speaker(&pool, "s1", "Maja B.").await.unwrap());
    assert_eq!(journal(&pool).await, rows(&[("lines", "m1/lines/0", "upsert")]));
}

#[tokio::test]
async fn off_signing_out_and_evicting_write_nothing_and_on_they_only_pause_or_mark() {
    let pool = test_pool().await;
    seed(&pool).await;
    let before = snapshot(&pool).await;
    crate::sync::note_signed_out(&pool).await;
    {
        let mut conn = pool.acquire().await.unwrap();
        crate::sync::mark_evicted(&mut conn, "m1").await.unwrap();
    }
    assert_eq!(snapshot(&pool).await, before, "sync off: not a byte changes");

    enable_for_test(&pool).await;
    crate::sync::note_signed_out(&pool).await;
    let after = snapshot(&pool).await;
    assert!(after["app_settings"].iter().any(|r| r.contains("sync_paused")), "paused, nothing else");
    assert_eq!(after["meetings"], before["meetings"]);
    assert!(after["sync_journal"].is_empty());
}

// ---- Deleting the Skjald Cloud account --------------------------------------------------------

#[tokio::test]
async fn off_deleting_the_account_does_not_touch_sync_state() {
    let pool = test_pool().await;
    seed(&pool).await;
    let before = snapshot(&pool).await;
    let result = crate::cloud::account::delete_account(&pool).await;
    assert!(!result.service_deleted);
    let after = snapshot(&pool).await;
    // (Signing out clears the three cloud_* settings, as it always did.) Nothing sync-related appears.
    assert!(after["sync_journal"].is_empty());
    assert!(after["app_settings"].iter().all(|r| !r.contains("'sync_")), "no sync setting was written");
    assert_eq!(after["meetings"], before["meetings"], "local data is kept");
}

#[tokio::test]
async fn on_deleting_the_account_stops_sync_and_keeps_local_data() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    MeetingsRepository::update_meeting_title(&pool, "m1", "x").await.unwrap();
    assert_eq!(journal(&pool).await.len(), 1);
    crate::cloud::account::delete_account(&pool).await;
    assert!(journal(&pool).await.is_empty());
    {
        let mut conn = pool.acquire().await.unwrap();
        assert!(!super::is_enabled(&mut conn).await);
    }
    assert_eq!(snapshot(&pool).await["meetings"].len(), 2);
}

// ---- The delete sites are pinned --------------------------------------------------------------

/// OPEN J1 chose explicit journal calls, so a new `DELETE FROM <synced table>` is exactly how a path
/// gets forgotten. This pins every one in the non-test source of skjald-core and skjald-ffi: add a
/// site and this fails until someone has decided what it does to the journal and says so here.
#[test]
fn delete_sites_are_pinned() {
    use std::path::Path;
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|e| e == "rs") {
                out.push(p);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![];
    walk(&root.join("src"), &mut files);
    walk(&root.join("../skjald-ffi/src"), &mut files);
    let synced = ["meetings", "transcripts", "summary_processes", "outcome_ticks", "transcript_edits", "meeting_notes", "meeting_typed_notes", "quotes", "tags", "meeting_markers", "meeting_gaps"];
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        // Test modules sit at the bottom of each file: only the code above the first one counts.
        let code = text.split("#[cfg(test)]").next().unwrap();
        if file.starts_with(root.join("src/sync")) {
            continue; // this module's own tests spell the statements out
        }
        let mut n = 0;
        for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for table in synced {
                n += line.matches(&format!("DELETE FROM {table}")).count();
            }
            // Statements built with format!("DELETE FROM {table} ...") or {DELIVERY_WHERE}-style splices.
            n += line.matches("DELETE FROM {").count();
        }
        if n > 0 {
            let rel = file.strip_prefix(root).unwrap_or(&file).to_string_lossy().replace("\\", "/");
            found.insert(rel, n);
        }
    }
    let expected: BTreeMap<String, usize> = [
        // Person's delete: journals via record_meeting_deleted.
        ("src/database/repositories/meeting.rs", 4),
        // Untick / revert a correction / remove a quote / remove a tag: each journals a delete.
        ("src/sessions/ticks.rs", 2),
        ("src/database/repositories/transcript_edit.rs", 1),
        ("src/database/repositories/quote.rs", 1),
        ("src/database/repositories/tag.rs", 1),
        // Erasure and wipe: lines (record_line_removed), whole sessions (record_meeting_deleted). The
        // sixth is the cleanup of `transcript_edits_detached` (corrections parked by a re-transcription,
        // PR #157): a local-only table that is NOT synced, matched here only because its name starts
        // with `transcript_edits`. It needs no journal call.
        ("src/settings/privacy/erasure.rs", 6),
        // Saving a NEW recording replaces its markers, gaps, typed notes and consent (creation, not a
        // person's delete). NOT journaled yet: the create paths are the engine PR's (see the PR text).
        ("src/database/repositories/recording_extras.rs", 1),
        // The calendar cache's own table; not synced.
        ("src/calendar/store.rs", 1),
        // Retention sweep: deliberately NOT journaled (decision 5; becomes an eviction later).
        ("src/settings/retention.rs", 2),
        // Re-transcribe (`replace_transcript`): the delete is followed, in the same transaction, by
        // `sync::generation::after_replace` (tombstones, new generation, new chunks and corrections).
        ("src/whisper/carry_over.rs", 1),
        // A take that starts waiting for Skjald Cloud drops the "being written" placeholder its upload attempt
        // made (a PENDING row with no result); no outcome, no person's data, so it needs no journal call.
        ("src/cloud/waiting.rs", 1),
        // Cloud "transcribe again" (`replace_all_lines`): same shape as `carry_over::replace_transcript`, and
        // followed in the same transaction by `sync::generation::after_replace`.
        ("src/cloud/store.rs", 1),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), *v))
    .collect();
    assert_eq!(found, expected, "a DELETE FROM a synced table appeared, moved or went away");
}

// ---- Transcribing again (sync::generation) -----------------------------------------------------------

fn new_rows() -> Vec<crate::whisper::carry_over::Row> {
    ["Maja Bergman said ship it", "Lock the scope", "One more line"]
        .iter()
        .enumerate()
        .map(|(i, t)| crate::whisper::carry_over::Row {
            id: format!("new-{i}"),
            text: t.to_string(),
            timestamp: "00:00".into(),
            start: i as f64 * 3.0,
            end: i as f64 * 3.0 + 2.0,
            confidence: None,
            uncertain_word: None,
            uncertain_start: None,
            uncertain_end: None,
        })
        .collect()
}

#[tokio::test]
async fn off_transcribing_again_touches_exactly_what_it_always_touched() {
    let pool = test_pool().await;
    seed(&pool).await;
    let before = snapshot(&pool).await;
    crate::whisper::carry_over::replace_transcript(&pool, "m1", 30.0, &new_rows()).await.unwrap();
    let after = snapshot(&pool).await;
    // The tables the carry-over and the replacement write, and nothing else; in particular no sync table.
    let touched = changed(&before, &after);
    assert!(touched.is_subset(&set(&["transcripts", "transcript_edits", "transcript_edits_detached", "quotes", "meetings"])), "{touched:?}");
    assert!(touched.iter().all(|t| !t.starts_with("sync_")), "{touched:?}");
    assert_dormant(&before, &after);
    for t in ["sync_lines_gen", "sync_retired_lines", "sync_dirty"] {
        assert!(after[t].is_empty(), "{t}");
    }
    assert_eq!(after["transcripts"].len(), 3 + 1, "three new lines and the other session's one");
    let triggers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'sync%'").fetch_one(&pool).await.unwrap();
    assert_eq!(triggers, 0, "no trigger exists while sync is off");
}

#[tokio::test]
async fn on_transcribing_again_for_a_meeting_the_service_does_not_know_only_starts_a_generation() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    crate::whisper::carry_over::replace_transcript(&pool, "m1", 30.0, &new_rows()).await.unwrap();
    assert!(journal(&pool).await.is_empty(), "nothing was ever sent for it: nothing to tombstone or send now");
    let gen: Vec<String> = sqlx::query_scalar("SELECT meeting_id FROM sync_lines_gen").fetch_all(&pool).await.unwrap();
    assert_eq!(gen, vec!["m1".to_string()]);
    let retired: Vec<String> = sqlx::query_scalar("SELECT line_id FROM sync_retired_lines ORDER BY line_id").fetch_all(&pool).await.unwrap();
    assert_eq!(retired, vec!["l1".to_string(), "l2".to_string()]);
}

#[tokio::test]
async fn on_transcribing_again_tombstones_what_the_service_holds_and_queues_the_new_transcript() {
    let pool = test_pool().await;
    seed(&pool).await;
    enable_for_test(&pool).await;
    for (kind, id) in [("meeting", "m1"), ("lines", "m1/lines/0"), ("edits", "m1/edits/l2")] {
        x(&pool, &format!("INSERT INTO sync_remote (kind, object_id, hlc, deleted, seq) VALUES ('{kind}', '{id}', '0001760000000-00000-aaaaaaaa', 0, 1)")).await;
    }
    crate::whisper::carry_over::replace_transcript(&pool, "m1", 30.0, &new_rows()).await.unwrap();
    let j = journal(&pool).await;
    assert_eq!(j.len(), 4, "{j:?}");
    assert!(j.contains(&("lines".into(), "m1/lines/0".into(), "delete".into())));
    assert!(j.contains(&("edits".into(), "m1/edits/l2".into(), "delete".into())));
    assert!(j.contains(&("meeting".into(), "m1".into(), "upsert".into())));
    assert!(j.iter().any(|(k, id, op)| k == "lines" && id.starts_with("m1/lines/g") && id.ends_with("/0") && op == "upsert"), "{j:?}");
}

// ---- The migration, on a database that already holds data ------------------------------------

/// The database a user has today: every migration before this one, with real-shaped rows in it.
/// Migrating must keep every row exactly, add only NULL columns, and be safe to run again.
#[tokio::test]
async fn the_migration_keeps_existing_rows_and_only_adds_null_columns() {
    use sqlx::migrate::Migrator;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::borrow::Cow;

    const THIS: i64 = 20261012010000;
    // The last of the three sync migrations. Later migrations (professional use, ...) have their own tests.
    const LAST_SYNC: i64 = 20261014000000;
    let sync_era = Migrator {
        migrations: Cow::Owned(crate::MIGRATOR.iter().filter(|m| m.version <= LAST_SYNC).cloned().collect()),
        ignore_missing: false,
        locking: true,
        no_tx: false,
    };
    let previous: Vec<_> = crate::MIGRATOR.iter().filter(|m| m.version < THIS).cloned().collect();
    assert!(previous.len() + 3 == sync_era.iter().count(), "the foundation, the engine and the scale migration are the newest three up to LAST_SYNC");
    let before_schema = Migrator { migrations: Cow::Owned(previous), ignore_missing: false, locking: true, no_tx: false };

    let dir = tempfile::tempdir().unwrap();
    let options = SqliteConnectOptions::new().filename(dir.path().join("db.sqlite")).create_if_missing(true);
    let pool = SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
    before_schema.run(&pool).await.unwrap();
    seed(&pool).await;
    x(&pool, "UPDATE meetings SET held_at = '2026-10-02T00:00:00+00:00', folder_path = '/x/y', source = 'watch' WHERE id = 'm2'").await;
    let old = snapshot(&pool).await;
    assert!(!old.contains_key("sync_journal"));

    sync_era.run(&pool).await.unwrap();
    let new = snapshot(&pool).await;

    let added: BTreeMap<&str, usize> =
        [("meetings", 3), ("outcome_ticks", 1), ("transcript_edits", 1), ("meeting_typed_notes", 1), ("tags", 2)].into();
    for (table, rows) in &old {
        let suffix = "|NULL".repeat(added.get(table.as_str()).copied().unwrap_or(0));
        let expected: Vec<String> = rows.iter().map(|r| format!("{r}{suffix}")).collect();
        assert_eq!(new[table], expected, "{table}: every old row survives unchanged, new columns NULL");
    }
    assert!(new["sync_journal"].is_empty());
    assert_eq!(new["app_settings"], old["app_settings"], "the migration writes no setting");

    // Running the migrator again is a no-op, and the schema is consistent.
    sync_era.run(&pool).await.unwrap();
    assert_eq!(snapshot(&pool).await, new);
    let violations: Vec<String> = sqlx::query_scalar("SELECT \"table\" FROM pragma_foreign_key_check").fetch_all(&pool).await.unwrap();
    assert!(violations.is_empty(), "{violations:?}");

    // The app's own operations still work on the migrated database, and sync stays off.
    assert!(MeetingsRepository::delete_meeting(&pool, "m1").await.unwrap());
    TagsRepository::ensure(&pool, "New").await.unwrap();
    let end = snapshot(&pool).await;
    assert!(end["sync_journal"].is_empty());
    assert_eq!(end["app_settings"], old["app_settings"]);
}

/// The database a 20261019 TestFlight tester has: every migration EXCEPT `add_cloud_waiting`, which sorts before
/// `sync_foundation` (already applied there) and arrived later. The app opens the database with
/// `MIGRATOR.run` (`database::open`), `ignore_missing: false`: the out-of-order migration must apply without a
/// VersionMissing / VersionMismatch error, keep every row, and a second run must change nothing.
#[tokio::test]
async fn an_older_numbered_migration_arriving_after_a_newer_one_applies_cleanly() {
    use sqlx::migrate::Migrator;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::borrow::Cow;

    const LATE: i64 = 20261012000000;
    assert!(crate::MIGRATOR.iter().any(|m| m.version == LATE), "add_cloud_waiting exists");
    assert!(!crate::MIGRATOR.ignore_missing, "production opens with ignore_missing = false");
    let tester: Vec<_> = crate::MIGRATOR.iter().filter(|m| m.version != LATE).cloned().collect();
    assert!(tester.iter().any(|m| m.version > LATE), "a newer migration is already applied there");
    let tester_schema = Migrator { migrations: Cow::Owned(tester), ignore_missing: false, locking: true, no_tx: false };

    let dir = tempfile::tempdir().unwrap();
    let options = SqliteConnectOptions::new().filename(dir.path().join("db.sqlite")).create_if_missing(true);
    let pool = SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
    tester_schema.run(&pool).await.unwrap();
    seed(&pool).await;
    x(&pool, "UPDATE meetings SET held_at = '2026-10-02T00:00:00+00:00', folder_path = '/x/y', source = 'watch' WHERE id = 'm2'").await;
    // A sync journal row, written the way the app writes one.
    enable_for_test(&pool).await;
    {
        let mut tx = pool.begin().await.unwrap();
        crate::sync::journal::record_upsert(&mut tx, crate::sync::journal::ObjectKind::Meeting, "m1").await.unwrap();
        tx.commit().await.unwrap();
    }
    let old = snapshot(&pool).await;
    assert!(!old["sync_journal"].is_empty(), "a journal row is seeded");
    let cols_before: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('meetings')").fetch_all(&pool).await.unwrap();
    assert!(!cols_before.iter().any(|c| c == "cloud_wait_reason"));

    crate::MIGRATOR.run(&pool).await.expect("the full migrator runs on a 20261019 database");

    let cols: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('meetings')").fetch_all(&pool).await.unwrap();
    for c in ["cloud_wait_reason", "cloud_wait_since", "cloud_wait_attempts", "cloud_wait_next_at", "write_on_phone"] {
        assert!(cols.iter().any(|x| x == c), "meetings.{c} exists");
    }
    let applied: Vec<i64> = sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success = 1").fetch_all(&pool).await.unwrap();
    assert!(applied.contains(&LATE));
    assert_eq!(applied.len(), crate::MIGRATOR.iter().count());

    let new = snapshot(&pool).await;
    for (table, rows) in &old {
        let suffix = if table == "meetings" { "|NULL|NULL|0|NULL|NULL" } else { "" };
        let expected: Vec<String> = rows.iter().map(|r| format!("{r}{suffix}")).collect();
        assert_eq!(new[table], expected, "{table}: every row survives, new columns at their defaults");
    }

    crate::MIGRATOR.run(&pool).await.expect("a second run");
    assert_eq!(snapshot(&pool).await, new, "a second run is a no-op");
    let violations: Vec<String> = sqlx::query_scalar("SELECT \"table\" FROM pragma_foreign_key_check").fetch_all(&pool).await.unwrap();
    assert!(violations.is_empty(), "{violations:?}");
}

/// The database a 20261020 TestFlight tester has: every migration except the two that arrived after it,
/// `add_transcription_engine_record` (20261012000500, sorts BEFORE `sync_foundation`) and `sync_engine`
/// (20261013000000). The app opens the database with `MIGRATOR.run` (`ignore_missing: false`).
#[tokio::test]
async fn the_migrations_added_after_20261020_apply_cleanly_to_that_database() {
    use sqlx::migrate::Migrator;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::borrow::Cow;

    const NEW: [i64; 2] = [20261012000500, 20261013000000];
    assert!(!crate::MIGRATOR.ignore_missing);
    for v in NEW {
        assert!(crate::MIGRATOR.iter().any(|m| m.version == v), "{v} exists");
    }
    let tester: Vec<_> = crate::MIGRATOR.iter().filter(|m| !NEW.contains(&m.version)).cloned().collect();
    assert!(tester.iter().any(|m| m.version == 20261012010000), "sync_foundation is already applied there");
    let tester_schema = Migrator { migrations: Cow::Owned(tester), ignore_missing: false, locking: true, no_tx: false };

    let dir = tempfile::tempdir().unwrap();
    let options = SqliteConnectOptions::new().filename(dir.path().join("db.sqlite")).create_if_missing(true);
    let pool = SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
    tester_schema.run(&pool).await.unwrap();
    seed(&pool).await;
    x(&pool, "UPDATE meetings SET held_at = '2026-10-02T00:00:00+00:00', folder_path = '/x/y', source = 'watch', cloud_wait_reason = 'offline', cloud_wait_attempts = 2 WHERE id = 'm2'").await;
    // A journal row as the foundation schema holds it (the new code's writer needs the newer tables).
    x(&pool, "INSERT INTO sync_journal (kind, object_id, hlc, op, created_at, updated_at) VALUES ('meeting', 'm1', '0000000000001-0000-dev', 'upsert', '2026-10-02T00:00:00+00:00', '2026-10-02T00:00:00+00:00')").await;
    let old = snapshot(&pool).await;
    assert!(!old["sync_journal"].is_empty());
    assert!(!old.contains_key("sync_remote"));

    crate::MIGRATOR.run(&pool).await.expect("the full migrator runs on a 20261020 database");

    let col = |t: &'static str, c: &'static str| {
        let pool = pool.clone();
        async move {
            let cols: Vec<String> = sqlx::query_scalar(&format!("SELECT name FROM pragma_table_info('{t}')")).fetch_all(&pool).await.unwrap();
            cols.iter().any(|x| x == c)
        }
    };
    for (t, c) in [("meetings", "transcription_engines"), ("meetings", "transcription_language"), ("tags", "id"), ("sync_journal", "backfill")] {
        assert!(col(t, c).await, "{t}.{c} exists");
    }
    let applied: Vec<i64> = sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success = 1").fetch_all(&pool).await.unwrap();
    for v in NEW {
        assert!(applied.contains(&v));
    }
    assert_eq!(applied.len(), crate::MIGRATOR.iter().count());

    let new = snapshot(&pool).await;
    for (table, rows) in &old {
        let suffix = match table.as_str() {
            "meetings" => "|NULL|NULL",
            "tags" => "|NULL",
            "sync_journal" => "|0",
            _ => "",
        };
        let expected: Vec<String> = rows.iter().map(|r| format!("{r}{suffix}")).collect();
        assert_eq!(new[table], expected, "{table}: every row survives, new columns at their defaults");
    }
    for t in ["sync_remote"] {
        assert!(new.get(t).is_some_and(|r| r.is_empty()), "{t} is new and empty");
    }

    crate::MIGRATOR.run(&pool).await.expect("a second run");
    assert_eq!(snapshot(&pool).await, new, "a second run is a no-op");
    let violations: Vec<String> = sqlx::query_scalar("SELECT \"table\" FROM pragma_foreign_key_check").fetch_all(&pool).await.unwrap();
    assert!(violations.is_empty(), "{violations:?}");
}

/// OPEN J1 spike (run by hand: `cargo test -p skjald-core --lib j1_spike -- --ignored --nocapture`).
/// Times 5000 title updates on a file database: bare, with the dormant explicit call, with the
/// explicit call enabled, and with a SQL trigger that appends the journal row.
#[tokio::test]
#[ignore]
async fn j1_spike() {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::time::Instant;
    let dir = tempfile::tempdir().unwrap();
    let options = SqliteConnectOptions::new().filename(dir.path().join("db.sqlite")).create_if_missing(true);
    let pool = SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
    crate::MIGRATOR.run(&pool).await.unwrap();
    seed(&pool).await;
    const N: usize = 5000;

    async fn run(pool: &SqlitePool, explicit: bool) -> std::time::Duration {
        let t = Instant::now();
        for i in 0..N {
            let mut tx = pool.begin().await.unwrap();
            sqlx::query("UPDATE meetings SET title = ? WHERE id = 'm1'").bind(format!("t{i}")).execute(&mut *tx).await.unwrap();
            if explicit {
                crate::sync::journal::record_upsert(&mut tx, crate::sync::journal::ObjectKind::Meeting, "m1").await.unwrap();
            }
            tx.commit().await.unwrap();
        }
        t.elapsed()
    }
    let bare = run(&pool, false).await;
    let dormant = run(&pool, true).await;
    enable_for_test(&pool).await;
    let enabled = run(&pool, true).await;
    sqlx::query("DELETE FROM sync_journal").execute(&pool).await.unwrap();
    x(&pool, "CREATE TRIGGER j1 AFTER UPDATE OF title ON meetings BEGIN
        INSERT INTO sync_journal (kind, object_id, hlc, op, dirty, created_at, updated_at)
        VALUES ('meeting', NEW.id, '', 'upsert', 1, 'x', 'x')
        ON CONFLICT(kind, object_id) DO UPDATE SET dirty = 1, updated_at = 'x'; END").await;
    let trigger = run(&pool, false).await;
    println!("J1 spike, {N} title updates: bare {bare:?}, dormant call {dormant:?}, enabled call {enabled:?}, trigger (NULL hlc) {trigger:?}");
}

/// Professional use added two columns to `meetings`. A database from before it keeps every row, gets NULL in both,
/// and writes no setting: the switch stays off until a person turns it on.
#[tokio::test]
async fn the_professional_use_migration_adds_two_null_columns_and_changes_nothing_else() {
    use sqlx::migrate::Migrator;
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::borrow::Cow;

    const THIS: i64 = 20261213000000;
    let previous: Vec<_> = crate::MIGRATOR.iter().filter(|m| m.version < THIS).cloned().collect();
    assert!(previous.len() + 1 == crate::MIGRATOR.iter().filter(|m| m.version <= THIS).count());
    let before_schema = Migrator { migrations: Cow::Owned(previous), ignore_missing: false, locking: true, no_tx: false };

    let dir = tempfile::tempdir().unwrap();
    let options = SqliteConnectOptions::new().filename(dir.path().join("db.sqlite")).create_if_missing(true);
    let pool = SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
    before_schema.run(&pool).await.unwrap();
    seed(&pool).await;
    let old = snapshot(&pool).await;

    // Up to this migration only: later ones add columns of their own.
    let through: Vec<_> = crate::MIGRATOR.iter().filter(|m| m.version <= THIS).cloned().collect();
    let through_schema = Migrator { migrations: Cow::Owned(through), ignore_missing: false, locking: true, no_tx: false };
    through_schema.run(&pool).await.unwrap();
    let new = snapshot(&pool).await;
    for (table, rows) in &old {
        let suffix = if table == "meetings" { "|NULL|NULL" } else { "" };
        let expected: Vec<String> = rows.iter().map(|r| format!("{r}{suffix}")).collect();
        assert_eq!(new[table], expected, "{table}: every old row survives unchanged, the new columns NULL");
    }
    assert_eq!(new["app_settings"], old["app_settings"], "the migration writes no setting");
    assert!(!crate::professional::is_enabled(&pool).await, "off until a person turns it on");
    through_schema.run(&pool).await.unwrap();
    assert_eq!(snapshot(&pool).await, new, "a second run is a no-op");
}
