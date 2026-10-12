//! End to end: two or three independent cores (separate SQLite files, separate device ids, separate
//! key stores) syncing through the REAL service (cloud/, SYNC_ENABLED=1, embedded Postgres) over HTTP.
//!
//! Run it with `scripts/test-sync-e2e.sh`, which starts the service and sets
//! `SYNC_E2E_URL` (the API) and `SYNC_E2E_CTL` (the harness: server clock, maintenance sweeps, SQL).
//! Without them the test prints that it was skipped and passes.
//!
//! Each scenario uses its own account, so they cannot influence one another. What this does NOT
//! prove is listed in the pull request: no physical device, no push notification, no Keychain, no real
//! network conditions (the "kill" is an injected failure, not a signal).

use async_trait::async_trait;
use serde_json::{json, Value};
use skjald_core::cloud::account;
use skjald_core::database::repositories::meeting::MeetingsRepository;
use skjald_core::database::repositories::recording_extras::RecordingExtrasRepository;
use skjald_core::database::repositories::transcript_edit::TranscriptEditsRepository;
use skjald_core::sessions::actions::delete_meeting;
use skjald_core::sessions::ticks::set_tick;
use skjald_core::sync::crypto::{self, KeyStore, MemoryKeyStore, ObjectContext};
use skjald_core::sync::engine::*;
use skjald_core::sync::error::SyncError;
use skjald_core::sync::transport::*;
use skjald_core::sync::transport_http::HttpTransport;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

// ---- The world --------------------------------------------------------------------------------

struct World {
    base: String,
    ctl: String,
    http: reqwest::Client,
}

impl World {
    fn from_env() -> Option<World> {
        Some(World { base: std::env::var("SYNC_E2E_URL").ok()?, ctl: std::env::var("SYNC_E2E_CTL").ok()?, http: reqwest::Client::new() })
    }

    async fn ctl(&self, path: &str, body: Value) -> Value {
        let r = self.http.post(format!("{}{path}", self.ctl)).json(&body).send().await.unwrap();
        assert!(r.status().is_success(), "{path}: {}", r.status());
        r.json().await.unwrap()
    }

    async fn sql(&self, sql: &str, params: Vec<Value>) -> Vec<Value> {
        self.ctl("/ctl/sql", json!({ "sql": sql, "params": params })).await["rows"].as_array().cloned().unwrap_or_default()
    }

    async fn dump(&self) -> Value {
        self.ctl("/ctl/dump", json!({})).await
    }

    /// Objects the service holds for an account: (object id, kind, deleted).
    async fn objects(&self, email: &str) -> Vec<(String, String, bool)> {
        self.sql(
            "SELECT o.object_id, o.kind, o.deleted FROM sync_objects o JOIN accounts a ON a.id = o.account_id WHERE a.email = $1 ORDER BY o.seq",
            vec![json!(email)],
        )
        .await
        .into_iter()
        .map(|r| (r["object_id"].as_str().unwrap().to_string(), r["kind"].as_str().unwrap().to_string(), r["deleted"].as_bool().unwrap()))
        .collect()
    }

    async fn live(&self, email: &str) -> usize {
        self.objects(email).await.iter().filter(|o| !o.2).count()
    }
}

struct Dev {
    pool: SqlitePool,
    engine: Engine,
    keys: Arc<MemoryKeyStore>,
    _dir: tempfile::TempDir,
}

impl Dev {
    async fn new(world: &World, email: &str, name: &str) -> Dev {
        let dir = tempfile::tempdir().unwrap();
        let options = SqliteConnectOptions::new().filename(dir.path().join("skjald.sqlite")).create_if_missing(true);
        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
        skjald_core::MIGRATOR.run(&pool).await.unwrap();
        account::set_service_url(&pool, &world.base).await.unwrap();
        account::dev_sign_in(&pool, email).await.unwrap();
        let keys = Arc::new(MemoryKeyStore::new());
        let transport = Arc::new(HttpTransport::new(pool.clone()));
        let engine = Engine::new(pool.clone(), transport, keys.clone(), EngineConfig { device_name: name.into(), platform: "ios".into(), ..Default::default() });
        Dev { pool, engine, keys, _dir: dir }
    }

    async fn enable(&self, code: Option<&str>) -> Option<String> {
        self.engine.set_history_options(true).await.unwrap(); // the wider history, as before; the strict default has its own scenario
        let opts = EnableOptions { history: HistoryChoice::Last30Days, wifi_only_backfill: false, recovery_code: code.map(str::to_string) };
        match self.engine.enable(opts).await.expect("enable") {
            EnableOutcome::Enabled { new_recovery_code } => new_recovery_code,
            EnableOutcome::NeedsRecoveryCode => panic!("this device needs the recovery code"),
        }
    }

    async fn run(&self) -> RunReport {
        let r = self.engine.run_once(RunOptions::default()).await;
        assert_eq!(r.error, None, "{r:?}");
        r
    }

    async fn run_err(&self) -> SyncError {
        self.engine.run_once(RunOptions::default()).await.error.expect("the run should have stopped")
    }

    async fn text(&self, sql: &str) -> Option<String> {
        sqlx::query_scalar::<_, Option<String>>(sql).fetch_optional(&self.pool).await.unwrap().flatten()
    }

    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }

    async fn x(&self, sql: &str) {
        sqlx::query(sql).execute(&self.pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    async fn title(&self, id: &str) -> Option<String> {
        self.text(&format!("SELECT title FROM meetings WHERE id = '{id}'")).await
    }

    async fn set_title(&self, id: &str, title: &str) {
        assert!(MeetingsRepository::update_meeting_title(&self.pool, id, title).await.unwrap());
        // The next edit on the other device must be later by the wall clock, however fast this runs.
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
    }
}

/// A recorded meeting: two lines, an outcome with two actions, a typed note, a tag-less title.
async fn seed(d: &Dev, id: &str, title: &str, days_ago: i64, minutes: i64) {
    let start = chrono::Utc::now() - chrono::Duration::days(days_ago);
    let end = start + chrono::Duration::minutes(minutes);
    let (at, to) = (start.to_rfc3339(), end.to_rfc3339());
    d.x(&format!("INSERT INTO meetings (id, title, created_at, updated_at, started_at, ended_at, folder_path) VALUES ('{id}', '{title}', '{at}', '{at}', '{at}', '{to}', '/tmp/audio-{id}')")).await;
    d.x(&format!("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('spk-{id}', 'Maja Bergman', '{at}', '{at}')")).await;
    for (i, (t, sp)) in [("We ship on Friday", format!("spk-{id}")), ("Lock the scope", "speaker-me".to_string())].iter().enumerate() {
        d.x(&format!("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, speaker_id) VALUES ('{id}-l{i}', '{id}', '{t}', '00:0{i}', {}, {}, '{sp}')", i as f64 * 4.0, i as f64 * 4.0 + 3.0)).await;
    }
    let outcome = json!({ "markdown": "## Actions\n- Ship it\n- Write the notes\n" }).to_string().replace('\'', "''");
    d.x(&format!("INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES ('{id}', 'completed', '{at}', '{at}', '{outcome}')")).await;
    d.x(&format!("INSERT INTO meeting_typed_notes (id, meeting_id, t, text, created_at) VALUES ('{id}-n1', '{id}', 3.0, 'remember the budget', '{at}')")).await;
}

/// A fresh account with a plan, device A holding one meeting and synced, device B joined with the code.
struct Pair {
    email: String,
    a: Dev,
    b: Dev,
    code: String,
}

async fn pair(world: &World, label: &str) -> Pair {
    let email = format!("{label}-{}@example.com", uuid::Uuid::new_v4().simple());
    let a = Dev::new(world, &email, "A").await;
    world.ctl("/ctl/subscribe", json!({ "email": email, "tier": "personal" })).await;
    seed(&a, "meeting-1", "Kickoff", 0, 30).await;
    let code = a.enable(None).await.expect("the first device is shown the recovery code");
    a.run().await;
    let b = Dev::new(world, &email, "B").await;
    b.enable(Some(&code)).await;
    b.run().await;
    a.run().await;
    Pair { email, a, b, code }
}

/// Fault injection around the real transport.
struct Flaky {
    inner: Arc<dyn Transport>,
    /// Push, let the service accept it, then lose the answer.
    lose_answers: AtomicUsize,
    /// Fail before the service sees the push.
    fail_before: AtomicUsize,
}

#[async_trait]
impl Transport for Flaky {
    async fn account_id(&self) -> Result<String, TransportError> {
        self.inner.account_id().await
    }
    async fn register_device(&self, n: &str, p: &str, v: &str) -> Result<RemoteDevice, TransportError> {
        self.inner.register_device(n, p, v).await
    }
    async fn list_devices(&self, d: &str) -> Result<Vec<RemoteDevice>, TransportError> {
        self.inner.list_devices(d).await
    }
    async fn revoke_device(&self, d: &str, t: &str) -> Result<(), TransportError> {
        self.inner.revoke_device(d, t).await
    }
    async fn pull(&self, d: &str, s: &str, l: u32) -> Result<PullPage, TransportError> {
        self.inner.pull(d, s, l).await
    }
    async fn push(&self, d: &str, c: &[PushChange]) -> Result<PushResponse, TransportError> {
        if self.fail_before.load(Ordering::SeqCst) > 0 {
            self.fail_before.fetch_sub(1, Ordering::SeqCst);
            return Err(TransportError::Network("the connection dropped before the request".into()));
        }
        let r = self.inner.push(d, c).await?;
        if self.lose_answers.load(Ordering::SeqCst) > 0 {
            self.lose_answers.fetch_sub(1, Ordering::SeqCst);
            return Err(TransportError::Network("the connection dropped before the answer".into()));
        }
        Ok(r)
    }
    async fn status(&self, d: &str) -> Result<ServerStatus, TransportError> {
        self.inner.status(d).await
    }
    async fn put_keyring(&self, d: &str, k: &Keyring) -> Result<(), TransportError> {
        self.inner.put_keyring(d, k).await
    }
    async fn get_keyring(&self, d: &str) -> Result<Option<Keyring>, TransportError> {
        self.inner.get_keyring(d).await
    }
    async fn delete_data(&self, d: &str) -> Result<(), TransportError> {
        self.inner.delete_data(d).await
    }
    async fn enable(&self, d: &str) -> Result<(), TransportError> {
        self.inner.enable(d).await
    }
}

// ---- The scenarios ----------------------------------------------------------------------------

#[tokio::test]
async fn sync_end_to_end_against_the_real_service() {
    let Some(world) = World::from_env() else {
        eprintln!("SKIPPED: SYNC_E2E_URL / SYNC_E2E_CTL are not set (run scripts/test-sync-e2e.sh)");
        return;
    };
    let mut passed = Vec::new();
    macro_rules! scenario {
        ($name:literal, $body:expr) => {{
            eprintln!("--- {}", $name);
            $body.await;
            eprintln!("PASS {}", $name);
            passed.push($name);
        }};
    }

    scenario!("first enable and backfill (new meetings plus the last 30 days)", first_enable_and_backfill(&world));
    scenario!("an edit on A appears on B, and ticks, notes, corrections follow", edits_flow(&world));
    scenario!("rename on both devices offline: last writer wins and both converge", rename_lww(&world));
    scenario!("tick on A while B unticks: the set merges with tombstones", tick_set_merge(&world));
    scenario!("a note edited on both keeps the losing text as another version", note_other_version(&world));
    scenario!("delete on A and edit on B: older edit loses, newer edit restores", delete_vs_edit(&world));
    scenario!("a legal hold on B survives a remote delete", legal_hold(&world));
    scenario!("retention eviction on B is not restored and does not delete on A", eviction(&world));
    scenario!("a device behind a compaction gets a snapshot and loses nothing", stale_device(&world));
    scenario!("a revoked device stops and keeps its data", revoked_device(&world));
    scenario!("quota, hour cap and freeze are typed and never destructive", quota_and_freeze(&world));
    scenario!("a lost answer and an outage resume without duplicates or loss", kill_mid_sync(&world));
    scenario!("wrong recovery code, recovery on a third device, rotating the code", recovery_codes(&world));
    scenario!("the service holds only ciphertext", only_ciphertext(&world));
    scenario!("a record from a newer Skjald is kept and skipped", future_version(&world));
    scenario!("a device clock too far ahead is refused, not applied", clock_skew(&world));
    scenario!("turn off, delete my synced copy, other devices stop and keep data", turn_off_and_delete(&world));
    scenario!("account deletion erases the service side and keeps local data", account_deletion(&world));

    scenario!("meetings from before enabling never leave the device; the history flag restores the old behaviour", strict_history(&world));
    scenario!("transcribing again: more, fewer and the same lines, a correction made offline, both orders", retranscription(&world));

    eprintln!("\n{} scenarios passed:", passed.len());
    for p in passed {
        eprintln!("  ok  {p}");
    }
}

async fn first_enable_and_backfill(w: &World) {
    let email = format!("first-{}@example.com", uuid::Uuid::new_v4().simple());
    let a = Dev::new(w, &email, "A").await;
    w.ctl("/ctl/subscribe", json!({ "email": email })).await;
    seed(&a, "meeting-new", "Today", 0, 30).await;
    seed(&a, "meeting-20d", "Three weeks ago", 20, 30).await;
    seed(&a, "meeting-60d", "Two months ago", 60, 30).await;
    // Before sync is on nothing is journaled and nothing leaves the device.
    assert_eq!(a.count("SELECT COUNT(*) FROM sync_journal").await, 0);
    a.engine.set_history_options(true).await.unwrap();
    let (n, hours) = a.engine.history_preview(HistoryChoice::Last30Days).await.unwrap();
    assert_eq!(n, 2);
    assert!((hours - 1.0).abs() < 0.01, "{hours}");

    let code = a.enable(None).await.unwrap();
    assert_eq!(code.replace('-', "").len(), 32);
    let r = a.run().await;
    assert!(r.pushed >= 8, "{r:?}");
    let objects = w.objects(&email).await;
    assert!(objects.iter().any(|o| o.0 == "meeting-new" && o.1 == "meeting"));
    assert!(objects.iter().any(|o| o.0 == "meeting-20d"));
    assert!(objects.iter().all(|o| !o.0.starts_with("meeting-60d")), "older than the window stays on the device: {objects:?}");
    let st = a.engine.status().await.unwrap();
    assert!(st.enabled && st.pending_changes == 0 && st.last_synced_at.is_some());
    assert!((st.hours_used - 1.0).abs() < 0.01 && st.hours_cap == Some(200));

    let b = Dev::new(w, &email, "B").await;
    assert_eq!(b.engine.enable(EnableOptions::default()).await.unwrap(), EnableOutcome::NeedsRecoveryCode);
    b.enable(Some(&code)).await;
    b.run().await;
    assert_eq!(b.count("SELECT COUNT(*) FROM meetings").await, 2);
    assert_eq!(b.count("SELECT COUNT(*) FROM meetings WHERE id = 'meeting-60d'").await, 0);
    assert_eq!(b.count("SELECT COUNT(*) FROM transcripts").await, 4);
    assert_eq!(b.count("SELECT COUNT(*) FROM summary_processes").await, 2);
    assert_eq!(b.count("SELECT COUNT(*) FROM meeting_typed_notes").await, 2);
    assert_eq!(b.text("SELECT s.display_name FROM transcripts t JOIN speakers s ON s.id = t.speaker_id WHERE t.id = 'meeting-new-l0'").await.as_deref(), Some("Maja Bergman"));
    assert_eq!(b.text("SELECT speaker_id FROM transcripts WHERE id = 'meeting-new-l1'").await.as_deref(), Some("speaker-me"));
    assert_eq!(b.count("SELECT COUNT(*) FROM speakers WHERE voiceprint IS NOT NULL").await, 0, "no voice print ever arrives");
    assert_eq!(b.text("SELECT folder_path FROM meetings WHERE id = 'meeting-new'").await, None, "audio never syncs");
    assert_eq!(b.engine.devices().await.unwrap().len(), 2);

    // Extending the history later uploads the older meeting, deliberately.
    a.engine.extend_history(HistoryChoice::Everything).await.unwrap();
    a.run().await;
    b.run().await;
    assert_eq!(b.count("SELECT COUNT(*) FROM meetings").await, 3);
}

async fn edits_flow(w: &World) {
    let p = pair(w, "edits").await;
    p.a.set_title("meeting-1", "Kickoff, final").await;
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.title("meeting-1").await.as_deref(), Some("Kickoff, final"));

    set_tick(&p.a.pool, "meeting-1", "k1", true).await.unwrap();
    RecordingExtrasRepository::add_note(&p.a.pool, "meeting-1", "a note added afterwards").await.unwrap();
    TranscriptEditsRepository::set(&p.a.pool, "meeting-1", "meeting-1-l0", Some("We ship on Friday."), None).await.unwrap();
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.count("SELECT COUNT(*) FROM outcome_ticks WHERE item_key = 'k1'").await, 1);
    assert_eq!(p.b.count("SELECT COUNT(*) FROM meeting_typed_notes WHERE text = 'a note added afterwards'").await, 1);
    assert_eq!(p.b.text("SELECT text FROM transcript_edits WHERE line_id = 'meeting-1-l0'").await.as_deref(), Some("We ship on Friday."));

    // Reverting a correction is a tombstone.
    TranscriptEditsRepository::set(&p.a.pool, "meeting-1", "meeting-1-l0", Some("We ship on Friday"), None).await.unwrap();
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.count("SELECT COUNT(*) FROM transcript_edits").await, 0);

    // A tag, and then a rename of it, which is an update of one object.
    skjald_core::database::repositories::tag::TagsRepository::set_meeting_tag(&p.a.pool, "meeting-1", Some("Sales")).await.unwrap();
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.text("SELECT tag FROM meetings WHERE id = 'meeting-1'").await.as_deref(), Some("Sales"));
    skjald_core::database::repositories::tag::TagsRepository::rename(&p.a.pool, "Sales", "Revenue").await.unwrap();
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.text("SELECT tag FROM meetings WHERE id = 'meeting-1'").await.as_deref(), Some("Revenue"));
    assert_eq!(p.b.count("SELECT COUNT(*) FROM tags").await, 1);
}

async fn rename_lww(w: &World) {
    let p = pair(w, "lww").await;
    p.a.set_title("meeting-1", "From A").await;
    p.b.set_title("meeting-1", "From B").await; // later
    p.a.run().await;
    p.b.run().await;
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.a.title("meeting-1").await.as_deref(), Some("From B"));
    assert_eq!(p.b.title("meeting-1").await.as_deref(), Some("From B"));
    // The earlier write does not win by being synced later.
    p.a.set_title("meeting-1", "A again").await;
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.title("meeting-1").await.as_deref(), Some("A again"));
}

async fn tick_set_merge(w: &World) {
    let p = pair(w, "ticks").await;
    set_tick(&p.a.pool, "meeting-1", "k1", true).await.unwrap();
    p.a.run().await;
    p.b.run().await;
    // A ticks a second item while B unticks the first, both offline.
    set_tick(&p.a.pool, "meeting-1", "k2", true).await.unwrap();
    set_tick(&p.b.pool, "meeting-1", "k1", false).await.unwrap();
    p.a.run().await;
    p.b.run().await;
    p.a.run().await;
    for d in [&p.a, &p.b] {
        let keys: Vec<String> = sqlx::query_scalar("SELECT item_key FROM outcome_ticks ORDER BY item_key").fetch_all(&d.pool).await.unwrap();
        assert_eq!(keys, vec!["k2".to_string()]);
    }
    // Ticking the removed one again later brings it back on both.
    set_tick(&p.b.pool, "meeting-1", "k1", true).await.unwrap();
    p.b.run().await;
    p.a.run().await;
    assert_eq!(p.a.count("SELECT COUNT(*) FROM outcome_ticks").await, 2);
}

async fn note_other_version(w: &World) {
    let p = pair(w, "notes").await;
    assert!(RecordingExtrasRepository::edit_note(&p.a.pool, "meeting-1-n1", "budget is 40k").await.unwrap());
    tokio::time::sleep(std::time::Duration::from_millis(3)).await;
    assert!(RecordingExtrasRepository::edit_note(&p.b.pool, "meeting-1-n1", "budget is 50k").await.unwrap());
    p.a.run().await;
    p.b.run().await;
    p.a.run().await;
    p.b.run().await;
    let ta = p.a.text("SELECT text FROM meeting_typed_notes WHERE id = 'meeting-1-n1'").await.unwrap();
    let tb = p.b.text("SELECT text FROM meeting_typed_notes WHERE id = 'meeting-1-n1'").await.unwrap();
    assert_eq!(ta, tb);
    assert_eq!(ta, "budget is 50k", "the later edit is the note");
    for d in [&p.a, &p.b] {
        let others: Vec<String> = sqlx::query_scalar("SELECT text FROM sync_other_versions WHERE note_id = 'meeting-1-n1'").fetch_all(&d.pool).await.unwrap();
        assert_eq!(others, vec!["budget is 40k".to_string()], "the losing text is kept, not lost");
    }
    // An edit made after reading the other one is just the newer text.
    RecordingExtrasRepository::edit_note(&p.a.pool, "meeting-1-n1", "budget is 50k, confirmed").await.unwrap();
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.text("SELECT text FROM meeting_typed_notes WHERE id = 'meeting-1-n1'").await.as_deref(), Some("budget is 50k, confirmed"));
}

async fn delete_vs_edit(w: &World) {
    // 1. A deletes; B edited BEFORE the delete (offline): the delete wins.
    let p = pair(w, "del-old").await;
    p.b.set_title("meeting-1", "old edit").await;
    delete_meeting(&p.a.pool, "meeting-1", &[]).await.unwrap();
    p.a.run().await;
    let tombstones = w.objects(&p.email).await.iter().filter(|o| o.2).count();
    assert!(tombstones >= 4, "the delete reached the service as tombstones");
    p.b.run().await;
    assert_eq!(p.b.count("SELECT COUNT(*) FROM meetings").await, 0);
    assert_eq!(p.b.count("SELECT COUNT(*) FROM transcripts").await, 0);
    p.a.run().await;
    assert_eq!(p.a.count("SELECT COUNT(*) FROM meetings").await, 0);

    // 2. A deletes; B edits AFTER (offline): the newer edit restores the whole meeting on both.
    let p = pair(w, "del-new").await;
    delete_meeting(&p.a.pool, "meeting-1", &[]).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    p.b.set_title("meeting-1", "Kickoff (still needed)").await;
    p.a.run().await;
    p.b.run().await;
    p.a.run().await;
    p.b.run().await;
    p.a.run().await;
    for d in [&p.a, &p.b] {
        assert_eq!(d.title("meeting-1").await.as_deref(), Some("Kickoff (still needed)"));
        assert_eq!(d.count("SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'meeting-1'").await, 2, "the transcript came back with it");
        assert!(d.text("SELECT result FROM summary_processes WHERE meeting_id = 'meeting-1'").await.unwrap().contains("Ship it"));
        assert_eq!(d.text("SELECT text FROM meeting_typed_notes WHERE id = 'meeting-1-n1'").await.as_deref(), Some("remember the budget"));
    }
    // 3. After a restore, deleting again works and propagates.
    delete_meeting(&p.b.pool, "meeting-1", &[]).await.unwrap();
    p.b.run().await;
    p.a.run().await;
    assert_eq!(p.a.count("SELECT COUNT(*) FROM meetings").await, 0);
}

async fn legal_hold(w: &World) {
    let p = pair(w, "hold").await;
    skjald_core::settings::retention::set_hold(&p.b.pool, "meeting-1", true).await.unwrap();
    delete_meeting(&p.a.pool, "meeting-1", &[]).await.unwrap();
    p.a.run().await;
    let r = p.b.run().await;
    assert_eq!(r.apply.kept_by_hold, 1);
    assert_eq!(p.b.count("SELECT COUNT(*) FROM meetings WHERE id = 'meeting-1'").await, 1);
    assert_eq!(p.b.count("SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'meeting-1'").await, 2);
    assert_eq!(p.b.text("SELECT state FROM sync_meetings WHERE meeting_id = 'meeting-1'").await.as_deref(), Some("deleted_elsewhere"));
    // It stops syncing: a later edit here is not sent, and another run does not delete it.
    p.b.set_title("meeting-1", "kept by the hold").await;
    p.b.run().await;
    p.b.run().await;
    assert_eq!(p.b.title("meeting-1").await.as_deref(), Some("kept by the hold"));
    assert!(w.objects(&p.email).await.iter().all(|o| !o.0.starts_with("meeting-1") || o.2), "nothing live about it on the service");
}

async fn eviction(w: &World) {
    let p = pair(w, "evict").await;
    // What the retention sweep does with sync on: remove the text here, mark the meeting evicted.
    {
        let mut tx = p.b.pool.begin().await.unwrap();
        skjald_core::sync::mark_evicted(&mut tx, "meeting-1").await.unwrap();
        sqlx::query("DELETE FROM meetings WHERE id = 'meeting-1'").execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
    }
    let before = w.objects(&p.email).await;
    p.b.run().await;
    assert_eq!(w.objects(&p.email).await, before, "nothing was tombstoned or changed on the service");
    p.a.set_title("meeting-1", "edited on A after B evicted it").await;
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.count("SELECT COUNT(*) FROM meetings").await, 0, "a pull does not bring it back");
    assert_eq!(p.a.title("meeting-1").await.as_deref(), Some("edited on A after B evicted it"));
    // A delete on A later only forgets the stub on B.
    delete_meeting(&p.a.pool, "meeting-1", &[]).await.unwrap();
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.count("SELECT COUNT(*) FROM sync_meetings").await, 0);
}

async fn stale_device(w: &World) {
    let p = pair(w, "stale").await;
    let c = Dev::new(w, &p.email, "C").await;
    c.enable(Some(&p.code)).await;
    c.run().await;
    assert_eq!(c.count("SELECT COUNT(*) FROM meetings").await, 1);
    // C goes quiet. A deletes the meeting, makes another, and the service compacts the tombstones.
    delete_meeting(&p.a.pool, "meeting-1", &[]).await.unwrap();
    seed(&p.a, "meeting-2", "After the compaction", 0, 10).await;
    p.a.run().await;
    p.b.run().await;
    w.ctl("/ctl/compact", json!({ "days": 91 })).await;
    let removed = w.objects(&p.email).await.iter().filter(|o| o.2).count();
    assert_eq!(removed, 0, "the tombstones are gone from the service");
    // C edits locally, then syncs: it must be told to start over, and nothing of its own is lost.
    RecordingExtrasRepository::edit_note(&c.pool, "meeting-1-n1", "edited while away").await.unwrap();
    let r = c.run().await;
    assert!(r.snapshots >= 1, "{r:?}");
    assert_eq!(c.count("SELECT COUNT(*) FROM meetings WHERE id = 'meeting-2'").await, 1, "it caught up");
    assert_eq!(c.text("SELECT text FROM meeting_typed_notes WHERE id = 'meeting-1-n1'").await.as_deref(), Some("edited while away"), "the meeting it still holds is kept");
    // The ambiguous meeting is not pushed back to life (contract OPEN T1: no): only the one thing the
    // person edited went up, as the contract says ("it pushes it again only if the person edits it").
    let live: Vec<String> = w.objects(&p.email).await.into_iter().filter(|o| !o.2 && o.0.starts_with("meeting-1")).map(|o| o.0).collect();
    assert_eq!(live, vec!["meeting-1/typed/meeting-1-n1".to_string()], "{live:?}");
}

async fn revoked_device(w: &World) {
    let p = pair(w, "revoke").await;
    let devices = p.a.engine.devices().await.unwrap();
    let b_id = devices.iter().find(|d| d.name == "B").unwrap().id.clone();
    p.a.engine.revoke_device(&b_id).await.unwrap();
    p.b.set_title("meeting-1", "edited on the revoked device").await;
    let e = p.b.run_err().await;
    assert!(matches!(e, SyncError::SignInRequired | SyncError::DeviceRevoked), "{e:?}");
    assert_eq!(p.b.title("meeting-1").await.as_deref(), Some("edited on the revoked device"), "local data is kept");
    assert_eq!(p.b.count("SELECT COUNT(*) FROM transcripts").await, 2);
    let st = p.b.engine.status().await.unwrap();
    assert!(st.paused.is_some() && st.pending_changes > 0);
    // The rest of the account carries on, without the revoked edit.
    p.a.run().await;
    assert_eq!(p.a.title("meeting-1").await.as_deref(), Some("Kickoff"));
    assert_eq!(p.a.engine.devices().await.unwrap().len(), 1);
}

async fn quota_and_freeze(w: &World) {
    // --- hour cap: the plan allows 1 hour; two half hours fit, the third waits. Nothing is deleted.
    let email = format!("hours-{}@example.com", uuid::Uuid::new_v4().simple());
    let a = Dev::new(w, &email, "A").await;
    w.ctl("/ctl/subscribe", json!({ "email": email })).await;
    w.sql("UPDATE sync_plans SET sync_hours = 1 WHERE tier_id = 'personal'", vec![]).await;
    seed(&a, "meeting-1", "First half hour", 0, 30).await;
    seed(&a, "meeting-2", "Second half hour", 0, 30).await;
    seed(&a, "meeting-3", "Over the cap", 0, 30).await;
    a.enable(None).await;
    a.run().await;
    let st = a.engine.status().await.unwrap();
    assert_eq!(st.held_back_meetings, 1, "{st:?}");
    assert!(st.hours_over > 0.4 && st.hours_cap == Some(1));
    assert_eq!(a.count("SELECT COUNT(*) FROM meetings").await, 3);
    let held: String = a.text("SELECT meeting_id FROM sync_meetings WHERE state = 'held_back'").await.unwrap();
    assert!(w.objects(&email).await.iter().all(|o| !o.0.starts_with(&held)));
    // Edits to meetings that are already synced keep syncing at the cap.
    let synced = ["meeting-1", "meeting-2", "meeting-3"].into_iter().find(|m| *m != held).unwrap();
    a.set_title(synced, "edited at the cap").await;
    a.run().await;
    assert!(w.objects(&email).await.iter().any(|o| o.0 == synced));
    // The plan grows; the held meeting syncs.
    w.sql("UPDATE sync_plans SET sync_hours = 200 WHERE tier_id = 'personal'", vec![]).await;
    a.run().await;
    assert_eq!(a.engine.status().await.unwrap().held_back_meetings, 0);
    assert!(w.objects(&email).await.iter().any(|o| o.0 == held));

    // --- byte ceiling: new work is refused with a typed error and stays queued.
    let email = format!("bytes-{}@example.com", uuid::Uuid::new_v4().simple());
    let a = Dev::new(w, &email, "A").await;
    w.ctl("/ctl/subscribe", json!({ "email": email })).await;
    seed(&a, "meeting-1", "Kickoff", 0, 30).await;
    a.enable(None).await;
    w.sql("UPDATE sync_plans SET byte_ceiling = 900 WHERE tier_id = 'personal'", vec![]).await;
    let e = a.run_err().await;
    assert_eq!(e, SyncError::QuotaBytes);
    assert_eq!(a.count("SELECT COUNT(*) FROM transcripts").await, 2, "nothing was dropped");
    assert!(a.engine.status().await.unwrap().pending_changes > 0);
    w.sql("UPDATE sync_plans SET byte_ceiling = 314572800 WHERE tier_id = 'personal'", vec![]).await;
    a.run().await;
    assert_eq!(a.engine.status().await.unwrap().pending_changes, 0);

    // --- freeze: the plan ends. Reads still work, writes are refused, nothing is removed anywhere.
    let p = pair(w, "freeze").await;
    p.a.set_title("meeting-1", "edited while frozen").await;
    w.sql("UPDATE subscriptions SET status = 'expired', period_end = now() - interval '2 days' WHERE account_id = (SELECT id FROM accounts WHERE email = $1)", vec![json!(p.email)]).await;
    let e = p.a.run_err().await;
    assert!(matches!(e, SyncError::Frozen { .. }), "{e:?}");
    assert_eq!(p.a.engine.status().await.unwrap().paused.as_deref(), Some("frozen"));
    assert_eq!(p.a.title("meeting-1").await.as_deref(), Some("edited while frozen"));
    assert!(w.live(&p.email).await >= 4, "the service kept everything");
    // The plan comes back: the queued edit goes out and the other device gets it.
    w.ctl("/ctl/subscribe", json!({ "email": p.email, "tier": "personal" })).await;
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.title("meeting-1").await.as_deref(), Some("edited while frozen"));
}

async fn kill_mid_sync(w: &World) {
    let email = format!("kill-{}@example.com", uuid::Uuid::new_v4().simple());
    let a = Dev::new(w, &email, "A").await;
    w.ctl("/ctl/subscribe", json!({ "email": email })).await;
    for i in 0..4 {
        seed(&a, &format!("meeting-{i}"), &format!("Meeting {i}"), 0, 5).await;
    }
    a.enable(None).await;
    // The same database and keys, with faults injected between this device and the real service.
    let flaky = Arc::new(Flaky { inner: Arc::new(HttpTransport::new(a.pool.clone())), lose_answers: AtomicUsize::new(1), fail_before: AtomicUsize::new(0) });
    let engine = Engine::new(a.pool.clone(), flaky.clone(), a.keys.clone(), EngineConfig { device_name: "A".into(), platform: "ios".into(), ..Default::default() });

    // The service accepts the batch and the answer is lost (the process dies right after sending).
    let r = engine.run_once(RunOptions::default()).await;
    assert!(matches!(r.error, Some(SyncError::Network(_))), "{r:?}");
    let on_server = w.objects(&email).await.len();
    assert!(on_server > 0, "the service accepted the batch whose answer was lost");
    assert!(engine.status().await.unwrap().pending_changes > 0, "this device does not know it arrived");
    // The next run sends the same records again: duplicates, not copies; everything is acknowledged.
    let r = engine.run_once(RunOptions::default()).await;
    assert_eq!(r.error, None, "{r:?}");
    assert_eq!(w.objects(&email).await.len(), on_server, "no second copy");
    assert_eq!(engine.status().await.unwrap().pending_changes, 0);
    let ids: Vec<String> = w.objects(&email).await.into_iter().map(|o| o.0).collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(ids.len(), unique.len());

    // An outage before the request, with more work waiting.
    for i in 4..8 {
        seed(&a, &format!("meeting-{i}"), &format!("Meeting {i}"), 0, 5).await;
    }
    flaky.fail_before.store(1, Ordering::SeqCst);
    let r = engine.run_once(RunOptions::default()).await;
    assert!(r.error.is_some());
    assert_eq!(a.count("SELECT COUNT(*) FROM meetings").await, 8, "nothing local was touched");
    let r = engine.run_once(RunOptions::default()).await;
    assert_eq!(r.error, None, "{r:?}");
    // A second device receives all eight.
    let b = Dev::new(w, &email, "B").await;
    let code = engine.create_recovery_code().await.unwrap();
    b.enable(Some(&code)).await;
    b.run().await;
    assert_eq!(b.count("SELECT COUNT(*) FROM meetings").await, 8);
    assert_eq!(b.count("SELECT COUNT(*) FROM transcripts").await, 16);
}

async fn recovery_codes(w: &World) {
    let p = pair(w, "codes").await;
    let c = Dev::new(w, &p.email, "C").await;
    // Not a code at all: reported before any work. A well-formed code that is wrong opens nothing.
    let e = c.engine.enable(EnableOptions { recovery_code: Some("ABCD-EFGH".into()), ..Default::default() }).await.unwrap_err();
    assert!(matches!(e, SyncError::BadRecoveryCode(_)), "{e:?}");
    let stranger = crypto::RecoveryCode::generate().unwrap().display().to_string();
    let e = c.engine.enable(EnableOptions { recovery_code: Some(stranger), ..Default::default() }).await.unwrap_err();
    assert_eq!(e, SyncError::WrongRecoveryCode);
    assert!(!c.engine.is_enabled().await);
    assert_eq!(c.keys.current(&w.account_id(&p.email).await).unwrap(), None, "no key was kept");
    // The right code, typed the way a person types it (lower case, spaces).
    let typed = p.code.to_lowercase().replace('-', " ");
    c.enable(Some(&typed)).await;
    c.run().await;
    assert_eq!(c.count("SELECT COUNT(*) FROM transcripts").await, 2);
    assert_eq!(c.title("meeting-1").await.as_deref(), Some("Kickoff"));
    // A new code replaces the old one: the old one no longer opens the keyring on a fresh device.
    let fresh = p.a.engine.create_recovery_code().await.unwrap();
    assert_ne!(fresh, p.code);
    let d = Dev::new(w, &p.email, "D").await;
    let e = d.engine.enable(EnableOptions { recovery_code: Some(p.code.clone()), ..Default::default() }).await.unwrap_err();
    assert_eq!(e, SyncError::WrongRecoveryCode);
    d.enable(Some(&fresh)).await;
    d.run().await;
    assert_eq!(d.count("SELECT COUNT(*) FROM meetings").await, 1);
    // Edits from the third device reach the first.
    c.set_title("meeting-1", "from the recovered device").await;
    c.run().await;
    p.a.run().await;
    assert_eq!(p.a.title("meeting-1").await.as_deref(), Some("from the recovered device"));
}

impl World {
    async fn account_id(&self, email: &str) -> String {
        self.sql("SELECT id::text AS id FROM accounts WHERE email = $1", vec![json!(email)]).await[0]["id"].as_str().unwrap().to_string()
    }
}

async fn only_ciphertext(w: &World) {
    let p = pair(w, "cipher").await;
    RecordingExtrasRepository::edit_note(&p.a.pool, "meeting-1-n1", "the confidential figure is 41.7 million").await.unwrap();
    TranscriptEditsRepository::set(&p.a.pool, "meeting-1", "meeting-1-l0", Some("corrected: ship on Friday at nine"), None).await.unwrap();
    skjald_core::database::repositories::tag::TagsRepository::set_meeting_tag(&p.a.pool, "meeting-1", Some("Acquisition")).await.unwrap();
    p.a.run().await;
    let dump = w.dump().await;
    let account = w.account_id(&p.email).await;
    let mut rows = 0;
    let secrets = ["Kickoff", "Maja Bergman", "ship on Friday", "Lock the scope", "remember the budget", "41.7", "Write the notes", "Acquisition", "corrected", "confidential", "Ship it", "markdown"];
    for o in dump["objects"].as_array().unwrap() {
        if o["account_id"].as_str() != Some(&account) {
            continue;
        }
        rows += 1;
        let bytes = hex::decode(o["ct"].as_str().unwrap()).unwrap();
        let hay = format!("{}\u{0}{}\u{0}{}\u{0}{}", o["object_id"].as_str().unwrap(), o["kind"].as_str().unwrap(), o["hlc"].as_str().unwrap(), String::from_utf8_lossy(&bytes));
        for s in secrets {
            assert!(!hay.contains(s), "{s:?} appears in the clear in {}", o["object_id"]);
        }
        if !o["deleted"].as_bool().unwrap() {
            assert_eq!(bytes[0], 1, "envelope version byte");
            assert_eq!(bytes.len() as i64, o["size"].as_i64().unwrap());
        }
    }
    assert!(rows >= 5);
    let keyring = dump["state"].as_array().unwrap().iter().find(|s| s["account_id"].as_str() == Some(&account)).unwrap()["keyring"].to_string();
    for s in secrets {
        assert!(!keyring.contains(s));
    }
    // And the same bytes really are the content: a device with the key reads them.
    p.b.run().await;
    assert_eq!(p.b.text("SELECT text FROM meeting_typed_notes WHERE id = 'meeting-1-n1'").await.as_deref(), Some("the confidential figure is 41.7 million"));
    // Every table the service has, searched for any secret (accounts, sessions, devices, objects, state).
    for table in ["sync_objects", "sync_state", "devices", "sessions", "accounts"] {
        let all = w.sql(&format!("SELECT t::text AS row FROM {table} t"), vec![]).await;
        let text = serde_json::to_string(&all).unwrap();
        for s in ["41.7", "Maja Bergman", "Kickoff", "Acquisition", "confidential"] {
            assert!(!text.contains(s), "{s:?} found in table {table}");
        }
    }
}

async fn future_version(w: &World) {
    let p = pair(w, "future").await;
    // A newer Skjald writes an object this build cannot read (payload version 2), under the real key.
    let account = w.account_id(&p.email).await;
    let key = p.a.keys.current(&account).unwrap().unwrap();
    let hlc = format!("{:013}-00000-aaaaaaaa", chrono::Utc::now().timestamp_millis() + 60_000);
    let object_id = "meeting-1/typed/from-the-future";
    let doc = json!({ "v": 2, "fields": { "text": { "h": hlc, "v": "something new" } }, "newThing": true });
    let sealed = crypto::seal(&key, &ObjectContext { account_id: &account, kind: "typed", object_id, hlc: &hlc }, doc.to_string().as_bytes()).unwrap();
    let t = HttpTransport::new(p.a.pool.clone());
    let dev = sqlx::query_scalar::<_, String>("SELECT value FROM app_settings WHERE key = 'sync_server_device_id'").fetch_one(&p.a.pool).await.unwrap();
    let r = t.push(&dev, &[PushChange { object_id: object_id.into(), kind: "typed".into(), hlc: hlc.clone(), deleted: false, ciphertext: sealed.clone() }]).await.unwrap();
    assert_eq!(r.results[0].status, PushStatus::Accepted);
    let r = p.b.run().await;
    assert_eq!(r.apply.future, 1, "{r:?}");
    assert_eq!(p.b.count("SELECT COUNT(*) FROM meeting_typed_notes").await, 1, "not applied");
    assert_eq!(p.b.text("SELECT state FROM sync_inbox WHERE object_id = 'meeting-1/typed/from-the-future'").await.as_deref(), Some("future"));
    assert_eq!(p.b.text("SELECT hex(ciphertext) FROM sync_inbox WHERE object_id = 'meeting-1/typed/from-the-future'").await, Some(hex::encode_upper(&sealed)), "kept exactly as received");
    // Still there, still untouched, after more runs; and ordinary sync carries on around it.
    p.b.set_title("meeting-1", "ordinary edit").await;
    p.b.run().await;
    p.a.run().await;
    assert_eq!(p.a.title("meeting-1").await.as_deref(), Some("ordinary edit"));
    assert_eq!(p.b.engine.status().await.unwrap().newer_version_records, 1);
}

async fn clock_skew(w: &World) {
    let email = format!("skew-{}@example.com", uuid::Uuid::new_v4().simple());
    let a = Dev::new(w, &email, "A").await;
    w.ctl("/ctl/subscribe", json!({ "email": email })).await;
    seed(&a, "meeting-1", "Kickoff", 0, 30).await;
    a.enable(None).await;
    // The service's clock is 3 days behind this device's: every stamp looks like the future.
    w.ctl("/ctl/clock", json!({ "offsetMs": -3 * 86_400_000_i64 })).await;
    let e = a.run_err().await;
    w.ctl("/ctl/clock", json!({ "offsetMs": 0 })).await;
    assert_eq!(e, SyncError::ClockAhead);
    assert_eq!(a.count("SELECT COUNT(*) FROM transcripts").await, 2);
    assert!(a.engine.status().await.unwrap().pending_changes > 0);
    a.run().await;
    assert_eq!(a.engine.status().await.unwrap().pending_changes, 0);
}

async fn turn_off_and_delete(w: &World) {
    // Keep the copy.
    let p = pair(w, "off-keep").await;
    let before = w.live(&p.email).await;
    p.a.engine.disable(false).await.unwrap();
    assert!(!p.a.engine.is_enabled().await);
    assert_eq!(w.live(&p.email).await, before);
    assert_eq!(p.a.count("SELECT COUNT(*) FROM transcripts").await, 2);
    // Edits while off go nowhere and are caught up when it is turned on again.
    p.a.set_title("meeting-1", "edited while off").await;
    p.a.run_err().await;
    p.a.enable(None).await;
    p.a.run().await;
    p.b.run().await;
    assert_eq!(p.b.title("meeting-1").await.as_deref(), Some("edited while off"));

    // Delete my synced copy.
    let p = pair(w, "off-delete").await;
    p.a.engine.disable(true).await.unwrap();
    assert_eq!(w.objects(&p.email).await.len(), 0);
    assert!(w.sql("SELECT keyring FROM sync_state WHERE account_id = (SELECT id FROM accounts WHERE email = $1)", vec![json!(p.email)]).await.iter().all(|r| r["keyring"].is_null()));
    assert_eq!(p.a.count("SELECT COUNT(*) FROM meetings").await, 1, "local data untouched");
    // The other device finds out, switches sync off and keeps what it has.
    let e = p.b.run_err().await;
    assert_eq!(e, SyncError::SyncErased);
    assert!(!p.b.engine.is_enabled().await);
    assert_eq!(p.b.count("SELECT COUNT(*) FROM transcripts").await, 2);
    assert_eq!(p.b.count("SELECT COUNT(*) FROM meetings").await, 1);
    // Starting over from either device works: a new key, the data uploaded afresh.
    let code = p.b.enable(None).await.expect("a new recovery code, the old synced copy is gone");
    p.b.run().await;
    assert!(w.live(&p.email).await >= 4);
    assert_ne!(code, p.code);
}

async fn account_deletion(w: &World) {
    let p = pair(w, "acct-del").await;
    let id = w.account_id(&p.email).await;
    assert!(w.live(&p.email).await >= 4);
    let r = account::delete_account(&p.a.pool).await;
    assert!(r.service_deleted, "{r:?}");
    for table in ["sync_objects", "sync_state", "devices", "sessions"] {
        let n = w.sql(&format!("SELECT count(*)::int AS n FROM {table} WHERE account_id::text = $1"), vec![json!(id)]).await;
        assert_eq!(n[0]["n"], 0, "{table} still has rows of the deleted account");
    }
    // This device stopped syncing, kept every byte of local data and forgot the service.
    assert!(!p.a.engine.is_enabled().await);
    assert_eq!(p.a.count("SELECT COUNT(*) FROM meetings").await, 1);
    assert_eq!(p.a.count("SELECT COUNT(*) FROM transcripts").await, 2);
    assert_eq!(p.a.count("SELECT COUNT(*) FROM sync_journal").await, 0);
    assert_eq!(p.a.count("SELECT COUNT(*) FROM sync_remote").await, 0);
    // The other device's next run: its session died with the account.
    let e = p.b.run_err().await;
    assert!(matches!(e, SyncError::SignInRequired | SyncError::SyncErased | SyncError::DeviceRevoked), "{e:?}");
    assert_eq!(p.b.count("SELECT COUNT(*) FROM transcripts").await, 2);
}

// ---- Counsel: only meetings recorded after enabling sync ------------------------------------------------

async fn strict_history(w: &World) {
    let email = format!("strict-{}@example.com", uuid::Uuid::new_v4().simple());
    let a = Dev::new(w, &email, "A").await;
    w.ctl("/ctl/subscribe", json!({ "email": email })).await;
    seed(&a, "meeting-old", "Before sync", 0, 30).await;
    seed(&a, "meeting-older", "Long before", 20, 30).await;
    // Wider history is asked for; the options flag is off (the default), so it is not honoured.
    let opts = EnableOptions { history: HistoryChoice::Everything, wifi_only_backfill: false, recovery_code: None };
    let code = match a.engine.enable(opts).await.unwrap() {
        EnableOutcome::Enabled { new_recovery_code } => new_recovery_code.unwrap(),
        other => panic!("{other:?}"),
    };
    assert!(a.engine.extend_history(HistoryChoice::Last30Days).await.is_err());
    a.run().await;
    let objects = w.objects(&email).await;
    assert!(objects.iter().all(|o| !o.0.starts_with("meeting-old")), "nothing of a meeting from before enabling is sent: {objects:?}");
    // Editing one of them does not send it either.
    a.set_title("meeting-old", "Edited after enabling").await;
    a.run().await;
    assert!(w.objects(&email).await.iter().all(|o| !o.0.starts_with("meeting-old")));

    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    seed(&a, "meeting-new", "After", 0, 30).await;
    a.run().await;
    let objects = w.objects(&email).await;
    assert!(objects.iter().any(|o| o.0 == "meeting-new"));
    assert!(objects.iter().all(|o| !o.0.starts_with("meeting-old")));
    let b = Dev::new(w, &email, "B").await;
    let opts = EnableOptions { history: HistoryChoice::Last30Days, wifi_only_backfill: false, recovery_code: Some(code) };
    b.engine.enable(opts).await.unwrap();
    b.run().await;
    assert_eq!(b.count("SELECT COUNT(*) FROM meetings").await, 1);
    assert_eq!(b.title("meeting-new").await.as_deref(), Some("After"));

    // The flag on: the old behaviour.
    a.engine.set_history_options(true).await.unwrap();
    a.engine.extend_history(HistoryChoice::Everything).await.unwrap();
    a.run().await;
    b.run().await;
    assert_eq!(b.count("SELECT COUNT(*) FROM meetings").await, 3);
}

// ---- Transcribing again ------------------------------------------------------------------------------

async fn retranscribe(d: &Dev, lines: &[(&str, f64, f64)]) {
    let rows: Vec<skjald_core::whisper::carry_over::Row> = lines
        .iter()
        .enumerate()
        .map(|(i, (t, s, e))| skjald_core::whisper::carry_over::Row {
            id: format!("transcript-new-{}-{i}", uuid::Uuid::new_v4().simple()),
            text: t.to_string(),
            timestamp: "00:00".into(),
            start: *s,
            end: *e,
            confidence: None,
            uncertain_word: None,
            uncertain_start: None,
            uncertain_end: None,
        })
        .collect();
    skjald_core::whisper::carry_over::replace_transcript(&d.pool, "meeting-1", 100.0, &rows).await.unwrap();
}

async fn lines_of(d: &Dev) -> Vec<(String, String)> {
    sqlx::query_as("SELECT id, transcript FROM transcripts WHERE meeting_id = 'meeting-1' ORDER BY audio_start_time, id").fetch_all(&d.pool).await.unwrap()
}

async fn edits_of(d: &Dev) -> Vec<(String, Option<String>)> {
    sqlx::query_as("SELECT t.transcript, e.text FROM transcript_edits e JOIN transcripts t ON t.id = e.line_id ORDER BY t.audio_start_time, t.id").fetch_all(&d.pool).await.unwrap()
}

async fn parked_of(d: &Dev) -> Vec<(String, Option<String>)> {
    sqlx::query_as("SELECT reason, text FROM transcript_edits_detached WHERE meeting_id = 'meeting-1' ORDER BY old_line_id").fetch_all(&d.pool).await.unwrap()
}

async fn settle(a: &Dev, b: &Dev) {
    for _ in 0..3 {
        a.run().await;
        b.run().await;
    }
}

async fn converged(w: &World, p: &Pair) {
    settle(&p.a, &p.b).await;
    let (la, lb) = (lines_of(&p.a).await, lines_of(&p.b).await);
    assert_eq!(la, lb, "the same transcript, ids included");
    assert!(la.iter().all(|l| !l.0.starts_with("meeting-1-l")), "no line of the replaced transcript: {la:?}");
    assert_eq!(edits_of(&p.a).await, edits_of(&p.b).await);
    for d in [&p.a, &p.b] {
        assert_eq!(d.count("SELECT COUNT(*) FROM transcript_edits e WHERE NOT EXISTS (SELECT 1 FROM transcripts t WHERE t.id = e.line_id)").await, 0, "no orphan correction");
        assert_eq!(d.count("SELECT COUNT(*) FROM sync_journal WHERE dirty = 1").await, 0);
        assert_eq!(d.count("SELECT COUNT(*) FROM sync_inbox").await, 0);
    }
    // On the service the first generation's objects are tombstones and exactly one generation is live.
    let live: Vec<String> = w.objects(&p.email).await.into_iter().filter(|o| !o.2 && o.1 == "lines").map(|o| o.0).collect();
    let gens: std::collections::BTreeSet<String> = live.iter().map(|l| l.split('/').nth(2).unwrap_or("").to_string()).collect();
    assert_eq!(gens.len(), 1, "one live generation: {live:?}");
}

async fn retranscription(w: &World) {
    let t = [("We ship on Friday", 0.0, 3.0), ("Lock the scope", 4.0, 7.0)];

    // More lines, with a correction both devices hold.
    let p = pair(w, "rt-more").await;
    TranscriptEditsRepository::set(&p.a.pool, "meeting-1", "meeting-1-l0", Some("We ship on Friday, 5pm."), None).await.unwrap();
    settle(&p.a, &p.b).await;
    retranscribe(&p.a, &[t[0], t[1], ("One more", 8.0, 10.0), ("And another", 11.0, 13.0)]).await;
    converged(w, &p).await;
    assert_eq!(lines_of(&p.b).await.len(), 4);
    assert_eq!(edits_of(&p.b).await, vec![("We ship on Friday".to_string(), Some("We ship on Friday, 5pm.".to_string()))]);
    assert_eq!(w.objects(&p.email).await.iter().find(|o| o.0 == "meeting-1/lines/0").map(|o| o.2), Some(true));

    // Fewer lines: the correction of the line that went is parked on both.
    let p = pair(w, "rt-fewer").await;
    TranscriptEditsRepository::set(&p.a.pool, "meeting-1", "meeting-1-l1", Some("Lock the scope."), None).await.unwrap();
    settle(&p.a, &p.b).await;
    retranscribe(&p.a, &[t[0]]).await;
    converged(w, &p).await;
    assert_eq!(lines_of(&p.b).await.len(), 1);
    for d in [&p.a, &p.b] {
        assert_eq!(parked_of(d).await, vec![("no_match".to_string(), Some("Lock the scope.".to_string()))]);
    }

    // The same lines.
    let p = pair(w, "rt-same").await;
    TranscriptEditsRepository::set(&p.a.pool, "meeting-1", "meeting-1-l0", Some("We ship on Friday!"), None).await.unwrap();
    settle(&p.a, &p.b).await;
    retranscribe(&p.a, &t).await;
    converged(w, &p).await;
    assert_eq!(edits_of(&p.b).await.len(), 1);
    assert!(parked_of(&p.b).await.is_empty());

    // B corrected a line offline; A re-transcribed and synced; B follows, and A receives B's correction.
    let p = pair(w, "rt-offline").await;
    TranscriptEditsRepository::set(&p.b.pool, "meeting-1", "meeting-1-l1", Some("Lock the scope today."), None).await.unwrap();
    retranscribe(&p.a, &[t[0], t[1], ("Extra", 8.0, 10.0)]).await;
    p.a.run().await;
    converged(w, &p).await;
    assert_eq!(edits_of(&p.a).await, vec![("Lock the scope".to_string(), Some("Lock the scope today.".to_string()))]);

    // The same, but the engine heard other words: B's correction is parked, not lost, not resurrecting the old line.
    let p = pair(w, "rt-words").await;
    TranscriptEditsRepository::set(&p.b.pool, "meeting-1", "meeting-1-l1", Some("Lock the scope today."), None).await.unwrap();
    retranscribe(&p.a, &[t[0], ("Lock the cope", 4.0, 7.0)]).await;
    p.a.run().await;
    converged(w, &p).await;
    assert_eq!(parked_of(&p.b).await, vec![("text_changed".to_string(), Some("Lock the scope today.".to_string()))]);
    assert!(edits_of(&p.b).await.is_empty());

    // The other order: B syncs its correction against the old line first; A (offline) re-transcribed.
    let p = pair(w, "rt-reverse").await;
    retranscribe(&p.a, &[t[0], t[1]]).await;
    TranscriptEditsRepository::set(&p.b.pool, "meeting-1", "meeting-1-l1", Some("Lock the scope today."), None).await.unwrap();
    p.b.run().await;
    converged(w, &p).await;
    assert_eq!(edits_of(&p.a).await, vec![("Lock the scope".to_string(), Some("Lock the scope today.".to_string()))]);
    assert!(parked_of(&p.a).await.iter().any(|x| x.1.as_deref() == Some("Lock the scope today.")), "A parked the correction that named a replaced line");
    assert_eq!(w.objects(&p.email).await.iter().find(|o| o.0 == "meeting-1/edits/meeting-1-l1").map(|o| o.2), Some(true), "the stale correction is a tombstone");

    // Both re-transcribe at once: the later wins everywhere.
    let p = pair(w, "rt-both").await;
    retranscribe(&p.a, &[t[0]]).await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    retranscribe(&p.b, &[t[0], t[1], ("B only", 8.0, 9.0)]).await;
    converged(w, &p).await;
    assert_eq!(lines_of(&p.a).await.len(), 3);
}
