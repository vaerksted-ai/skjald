//! Sync at scale: the reconcile pass, the first-enable backfill, push batching and a cold pull-apply on a
//! database of realistic size, plus the proofs that the reconcile pass is incremental, bounded,
//! interruptible and changes no data.
//!
//! The size is a knob. The default (60 meetings of 200 lines) runs in a few seconds with the rest of the
//! suite; the figures in the pull request come from the big opt-in run:
//!
//! ```text
//! SYNC_SCALE_MEETINGS=3000 SYNC_SCALE_LINES=200 \
//!   cargo test -p skjald-core --lib --release sync::scale_tests::scale_benchmark -- --nocapture
//! ```
//!
//! (3,000 meetings and 600,000 lines.) Every row is seeded from a fixed generator, so two runs see the
//! same data. The database is a file in WAL mode with several connections, as the app has it, so the
//! "does a recording write wait" measurement means something.

use super::crypto::MemoryKeyStore;
use super::engine::*;
use super::fake::MemoryService;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn knob(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

async fn file_pool(dir: &tempfile::TempDir, name: &str, connections: u32) -> SqlitePool {
    let options = SqliteConnectOptions::new().filename(dir.path().join(name)).create_if_missing(true);
    let pool = SqlitePoolOptions::new().max_connections(connections).connect_with(options).await.unwrap();
    crate::MIGRATOR.run(&pool).await.unwrap();
    pool
}

/// A small deterministic generator (xorshift): the same seed gives the same database.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const WORDS: [&str; 24] = [
    "we", "ship", "on", "friday", "the", "budget", "needs", "approval", "from", "Bergman", "lock", "scope", "before", "QA", "week", "can", "you", "send",
    "notes", "to", "everyone", "after", "this", "call",
];

fn sentence(rng: &mut Rng) -> String {
    let n = 6 + rng.below(12);
    (0..n).map(|_| WORDS[rng.below(WORDS.len())]).collect::<Vec<_>>().join(" ")
}

/// What was seeded, for the checks.
struct Seeded {
    meetings: usize,
    lines: usize,
}

/// Meetings with transcripts of `lines_per` lines (each a sentence with a speaker), typed notes, ticks, an
/// outcome, markers, a tag, corrections on 3% of the lines and two quotes. Created over the last 400 days.
async fn seed_scale(pool: &SqlitePool, meetings: usize, lines_per: usize) -> Seeded {
    let mut rng = Rng(0x5eed_1234_abcd);
    let now = chrono::Utc::now();
    let mut tx = pool.begin().await.unwrap();
    for t in 0..30 {
        sqlx::query("INSERT INTO tags (name, created_at) VALUES (?, ?)").bind(format!("Tag {t}")).bind(now.to_rfc3339()).execute(&mut *tx).await.unwrap();
    }
    for s in 0..8 {
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES (?, ?, ?, ?)")
            .bind(format!("spk-{s}"))
            .bind(format!("Person {s}"))
            .bind(now.to_rfc3339())
            .bind(now.to_rfc3339())
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    let mut total_lines = 0;
    for chunk_start in (0..meetings).step_by(100) {
        let mut tx = pool.begin().await.unwrap();
        for m in chunk_start..(chunk_start + 100).min(meetings) {
            let id = format!("meeting-{m:05}");
            let start = now - chrono::Duration::days(rng.below(400) as i64) - chrono::Duration::minutes(rng.below(600) as i64);
            let end = start + chrono::Duration::minutes(20 + rng.below(60) as i64);
            let (at, to) = (start.to_rfc3339(), end.to_rfc3339());
            let tag = format!("Tag {}", rng.below(30));
            sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, started_at, ended_at, folder_path, tag, platform, source) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'zoom', 'recording')")
                .bind(&id)
                .bind(format!("Weekly sync {m}"))
                .bind(&at)
                .bind(&at)
                .bind(&at)
                .bind(&to)
                .bind(format!("/tmp/audio/{id}"))
                .bind(tag)
                .execute(&mut *tx)
                .await
                .unwrap();
            for l in 0..lines_per {
                sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration, speaker_id, confidence) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
                    .bind(format!("transcript-{m:05}-{l:05}"))
                    .bind(&id)
                    .bind(sentence(&mut rng))
                    .bind("00:00")
                    .bind(l as f64 * 6.0)
                    .bind(l as f64 * 6.0 + 5.0)
                    .bind(5.0)
                    .bind(format!("spk-{}", rng.below(8)))
                    .bind(0.5 + rng.below(50) as f64 / 100.0)
                    .execute(&mut *tx)
                    .await
                    .unwrap();
                total_lines += 1;
                if rng.below(100) < 3 {
                    sqlx::query("INSERT INTO transcript_edits (meeting_id, line_id, text, created_at) VALUES (?, ?, ?, ?)")
                        .bind(&id)
                        .bind(format!("transcript-{m:05}-{l:05}"))
                        .bind(sentence(&mut rng))
                        .bind(&at)
                        .execute(&mut *tx)
                        .await
                        .unwrap();
                }
            }
            let outcome = serde_json::json!({ "markdown": format!("## Actions\n- {}\n- {}\n- {}\n", sentence(&mut rng), sentence(&mut rng), sentence(&mut rng)) }).to_string();
            sqlx::query("INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES (?, 'completed', ?, ?, ?)").bind(&id).bind(&at).bind(&at).bind(outcome).execute(&mut *tx).await.unwrap();
            for n in 0..3 {
                sqlx::query("INSERT INTO meeting_typed_notes (id, meeting_id, t, text, created_at) VALUES (?, ?, ?, ?, ?)").bind(format!("{id}-n{n}")).bind(&id).bind(n as f64 * 60.0).bind(sentence(&mut rng)).bind(&at).execute(&mut *tx).await.unwrap();
            }
            for k in 0..4 {
                sqlx::query("INSERT INTO outcome_ticks (meeting_id, item_key, done_at) VALUES (?, ?, ?)").bind(&id).bind(format!("{k:016x}")).bind(&at).execute(&mut *tx).await.unwrap();
            }
            for k in 0..2 {
                sqlx::query("INSERT INTO meeting_markers (id, meeting_id, t, created_at) VALUES (?, ?, ?, ?)").bind(format!("{id}-mk{k}")).bind(&id).bind(k as f64 * 30.0).bind(&at).execute(&mut *tx).await.unwrap();
                sqlx::query("INSERT INTO quotes (id, meeting_id, line_id, start_seconds, end_seconds, speaker_name, text, created_at) VALUES (?, ?, NULL, ?, ?, 'Person 1', ?, ?)")
                    .bind(format!("{id}-q{k}"))
                    .bind(&id)
                    .bind(k as f64 * 10.0)
                    .bind(k as f64 * 10.0 + 5.0)
                    .bind(sentence(&mut rng))
                    .bind(&at)
                    .execute(&mut *tx)
                    .await
                    .unwrap();
            }
        }
        tx.commit().await.unwrap();
    }
    Seeded { meetings, lines: total_lines }
}

struct Dev {
    pool: SqlitePool,
    engine: Engine,
    _dir: tempfile::TempDir,
}

async fn dev(svc: &MemoryService, name: &str, limits: ReconcileLimits) -> Dev {
    let dir = tempfile::tempdir().unwrap();
    let pool = file_pool(&dir, "db.sqlite", 4).await;
    let engine = Engine::new(pool.clone(), svc.device(name), Arc::new(MemoryKeyStore::new()), EngineConfig { device_name: name.into(), ..Default::default() }).with_reconcile_limits(limits);
    Dev { pool, engine, _dir: dir }
}

async fn enable(d: &Dev, code: Option<&str>) -> Option<String> {
    d.engine.set_history_options(true).await.unwrap();
    let opts = EnableOptions { history: HistoryChoice::Everything, wifi_only_backfill: false, recovery_code: code.map(str::to_string) };
    match d.engine.enable(opts).await.unwrap() {
        EnableOutcome::Enabled { new_recovery_code } => new_recovery_code,
        EnableOutcome::NeedsRecoveryCode => panic!("needs a recovery code"),
    }
}

async fn count(pool: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// A digest of everything the engine syncs, to compare two devices or a database before and after.
async fn content_digest(pool: &SqlitePool) -> Vec<(String, i64, String)> {
    let mut out = Vec::new();
    for (name, sql) in [
        ("meetings", "SELECT COUNT(*), COALESCE(SUM(LENGTH(title)), 0) || group_concat(id || title, '') FROM (SELECT id, title FROM meetings ORDER BY id)"),
        ("lines", "SELECT COUNT(*), COALESCE(SUM(LENGTH(transcript)), 0) || (SELECT group_concat(substr(transcript, 1, 8), '') FROM (SELECT transcript FROM transcripts ORDER BY id LIMIT 500)) FROM transcripts"),
        ("edits", "SELECT COUNT(*), COALESCE(SUM(LENGTH(text)), 0) || '' FROM transcript_edits"),
        ("typed", "SELECT COUNT(*), COALESCE(SUM(LENGTH(text)), 0) || '' FROM meeting_typed_notes"),
        ("ticks", "SELECT COUNT(*), '0' FROM outcome_ticks"),
        ("outcomes", "SELECT COUNT(*), COALESCE(SUM(LENGTH(result)), 0) || '' FROM summary_processes"),
        ("quotes", "SELECT COUNT(*), COALESCE(SUM(LENGTH(text)), 0) || '' FROM quotes"),
        ("markers", "SELECT COUNT(*), '0' FROM meeting_markers"),
    ] {
        let (n, s): (i64, String) = sqlx::query_as(sql).fetch_one(pool).await.unwrap();
        out.push((name.to_string(), n, s));
    }
    out
}

fn ms(d: Duration) -> u128 {
    d.as_millis()
}

/// CPU time this process has used (user + system, all threads), in milliseconds. On a loaded machine wall time
/// says little; CPU time does not depend on how long the process waited for a core.
fn cpu_ms() -> u128 {
    #[repr(C)]
    struct Timeval {
        sec: i64,
        usec: i64,
    }
    #[repr(C)]
    struct Rusage {
        user: Timeval,
        sys: Timeval,
        rest: [i64; 14],
    }
    extern "C" {
        fn getrusage(who: i32, usage: *mut Rusage) -> i32;
    }
    let mut r = Rusage { user: Timeval { sec: 0, usec: 0 }, sys: Timeval { sec: 0, usec: 0 }, rest: [0; 14] };
    // SAFETY: RUSAGE_SELF = 0 and the struct matches the C layout on the 64-bit Unix targets the tests run on.
    unsafe { getrusage(0, &mut r) };
    ((r.user.sec + r.sys.sec) as u128) * 1000 + ((r.user.usec + r.sys.usec) as u128) / 1000
}

fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg").ok().unwrap_or_else(|| {
        std::process::Command::new("sysctl").args(["-n", "vm.loadavg"]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
    })
}

/// The big one: seeds, then times each stage and prints the figures. At the default size it doubles as a
/// fast regression test of the same path.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn scale_benchmark() {
    let meetings = knob("SYNC_SCALE_MEETINGS", 60);
    let lines_per = knob("SYNC_SCALE_LINES", 200);
    let svc = MemoryService::new();
    svc.set_sync_hours(Some(1_000_000)); // the hour cap has its own tests; this is about volume
    let a = dev(&svc, "a", ReconcileLimits::default()).await;

    let (t, c0) = (Instant::now(), cpu_ms());
    let seeded = seed_scale(&a.pool, meetings, lines_per).await;
    println!("SCALE seeded {} meetings, {} lines in {} ms; load average {}", seeded.meetings, seeded.lines, ms(t.elapsed()), load_average());

    // ---- Sync off: nothing at all. ----
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'sync%'").await, 0);
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM sync_dirty").await, 0);
    // A write with sync off leaves no trace (this is the recording path's cost when sync is off: none).
    sqlx::query("UPDATE transcripts SET transcript = transcript WHERE id = 'transcript-00000-00000'").execute(&a.pool).await.unwrap();
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM sync_dirty").await, 0);

    // ---- First enable: triggers installed, every meeting marked; the backfill plan is the first pass. ----
    let code = enable(&a, None).await.unwrap();
    assert_eq!(count(&a.pool, "SELECT COUNT(DISTINCT meeting_id) FROM sync_dirty").await as usize, meetings);
    let (t, c0) = (Instant::now(), cpu_ms());
    let first = a.engine.reconcile_pass(None).await.unwrap();
    println!(
        "SCALE first-enable backfill planning: {} meetings, {} batches, {} journal rows in {} ms (longest write transaction {} ms)",
        first.meetings, first.batches, first.journaled, ms(t.elapsed()), first.longest_write_ms
    );
    println!("SCALE   (cpu {} ms)", cpu_ms() - c0);
    assert_eq!(first.meetings, meetings);
    assert!(first.journaled >= meetings * 5);
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM sync_dirty").await, 0);
    assert_eq!(count(&a.pool, "SELECT COUNT(*) FROM sync_journal WHERE dirty = 1").await as usize, first.journaled);

    // ---- A launch with nothing changed: the cost the app pays every time. ----
    let (t, c0) = (Instant::now(), cpu_ms());
    let idle = a.engine.reconcile_pass(None).await.unwrap();
    println!("SCALE idle launch reconcile: {} meetings in {} ms (cpu {} ms)", idle.meetings, ms(t.elapsed()), cpu_ms() - c0);
    assert_eq!((idle.meetings, idle.journaled), (0, 0));

    // ---- Push: batches of at most 50 records until nothing is waiting. ----
    let (t, c0) = (Instant::now(), cpu_ms());
    let mut runs = 0;
    loop {
        let r = a.engine.run_once(RunOptions::default()).await;
        assert_eq!(r.error, None, "{r:?}");
        runs += 1;
        if count(&a.pool, "SELECT COUNT(*) FROM sync_journal WHERE dirty = 1").await == 0 {
            break;
        }
        assert!(runs < 400, "the push does not drain");
    }
    println!("SCALE push: {} objects live on the service after {} runs ({} service calls) in {} ms", svc.live_count(), runs, svc.pushes(), ms(t.elapsed()));
    println!("SCALE   push (cpu {} ms)", cpu_ms() - c0);
    assert!(svc.pushes() * 50 >= svc.live_count(), "a push carries at most 50 records");

    // ---- A few edits: only those meetings are read. ----
    for m in 0..5.min(meetings) {
        sqlx::query("UPDATE meeting_typed_notes SET text = 'edited' WHERE id = ?").bind(format!("meeting-{m:05}-n0")).execute(&a.pool).await.unwrap();
    }
    let (t, c0) = (Instant::now(), cpu_ms());
    let few = a.engine.reconcile_pass(None).await.unwrap();
    println!("SCALE five typed-note edits: reconcile read {} meetings, journaled {} in {} ms", few.meetings, few.journaled, ms(t.elapsed()));
    println!("SCALE   edits (cpu {} ms)", cpu_ms() - c0);
    assert_eq!(few.meetings, 5.min(meetings));
    assert_eq!(few.journaled, 5.min(meetings));

    assert_eq!(a.engine.run_once(RunOptions::default()).await.error, None);

    // ---- Cold pull-apply on a second, empty device. ----
    let b = dev(&svc, "b", ReconcileLimits::default()).await;
    enable(&b, Some(&code)).await;
    let (t, c0) = (Instant::now(), cpu_ms());
    let r = b.engine.run_once(RunOptions::default()).await;
    assert_eq!(r.error, None, "{r:?}");
    let cold = t.elapsed();
    println!("SCALE cold pull-apply: {} records pulled, {} applied in {} ms ({} lines on the new device)", r.pulled, r.apply.applied, ms(cold), count(&b.pool, "SELECT COUNT(*) FROM transcripts").await);
    println!("SCALE   cold pull-apply (cpu {} ms)", cpu_ms() - c0);
    // The device has to push what it learned to be at rest; a second run settles.
    let r2 = b.engine.run_once(RunOptions::default()).await;
    assert_eq!(r2.error, None);
    assert_eq!(count(&b.pool, "SELECT COUNT(*) FROM sync_journal WHERE dirty = 1").await, 0, "a device that only received has nothing to send");
    let (t, c0) = (Instant::now(), cpu_ms());
    let after_pull = b.engine.reconcile_pass(None).await.unwrap();
    println!("SCALE reconcile after a cold pull: {} meetings in {} ms", after_pull.meetings, ms(t.elapsed()));
    assert_eq!(after_pull.meetings, 0, "what apply wrote is not looked at again");
    let (da, db) = (content_digest(&a.pool).await, content_digest(&b.pool).await);
    for (x, y) in da.iter().zip(db.iter()) {
        assert_eq!((&x.0, x.1, x.2.chars().take(300).collect::<String>()), (&y.0, y.1, y.2.chars().take(300).collect::<String>()), "the second device holds what the first has");
    }

    // ---- A recording's writes while a full reconcile pass runs on the same database. ----
    {
        let mut c = a.pool.acquire().await.unwrap();
        super::dirty::mark_all(&mut c).await.unwrap();
    }
    let pool = a.pool.clone();
    let writer = tokio::spawn(async move {
        let mut worst = Duration::ZERO;
        let mut all = Vec::new();
        let begin = Instant::now();
        let mut i = 0u64;
        while begin.elapsed() < Duration::from_secs(60) && !DONE.load(std::sync::atomic::Ordering::SeqCst) {
            let (t, c0) = (Instant::now(), cpu_ms());
            let write = async {
                let mut tx = pool.begin().await?;
                sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration) VALUES (?, 'meeting-00000', 'live line', '00:00', ?, ?, 1.0)")
                    .bind(format!("live-{i}"))
                    .bind(100000.0 + i as f64)
                    .bind(100001.0 + i as f64)
                    .execute(&mut *tx)
                    .await?;
                tx.commit().await
            };
            if let Err(e) = write.await {
                eprintln!("SCALE a recording write failed: {e}");
            }
            let e = t.elapsed();
            worst = worst.max(e);
            all.push(e);
            i += 1;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        all.sort();
        (worst, all.get(all.len() * 99 / 100).copied().unwrap_or_default(), i)
    });
    let (t, c0) = (Instant::now(), cpu_ms());
    let full = a.engine.reconcile_pass(None).await.unwrap();
    DONE.store(true, std::sync::atomic::Ordering::SeqCst);
    let (worst, p99, writes) = writer.await.unwrap();
    println!(
        "SCALE full re-look at all {} meetings while a recording writes: pass {} ms in {} batches (longest write transaction {} ms); {} concurrent recording writes, slowest {} ms, p99 {} ms",
        full.meetings, ms(t.elapsed()), full.batches, full.longest_write_ms, writes, ms(worst), ms(p99)
    );
    DONE.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(worst < Duration::from_secs(5), "a recording write waited {worst:?}");
}

static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// ---- Batching, interruption, "nothing changes", coverage ---------------------------------------------

use crate::test_support::test_pool;

async fn small_dev(svc: &MemoryService, name: &str, limits: ReconcileLimits) -> (SqlitePool, Engine) {
    let pool = test_pool().await;
    let engine = Engine::new(pool.clone(), svc.device(name), Arc::new(MemoryKeyStore::new()), EngineConfig { device_name: name.into(), ..Default::default() }).with_reconcile_limits(limits);
    (pool, engine)
}

async fn journal_set(pool: &SqlitePool) -> Vec<(String, String, String)> {
    sqlx::query_as("SELECT kind, object_id, op FROM sync_journal WHERE dirty = 1 ORDER BY kind, object_id").fetch_all(pool).await.unwrap()
}

/// Every table the sync reads, as text, minus what the reconcile pass is allowed to write.
async fn data_snapshot(pool: &SqlitePool) -> Vec<(String, Vec<String>)> {
    let tables = ["transcripts", "transcript_edits", "meeting_typed_notes", "outcome_ticks", "summary_processes", "quotes", "meeting_markers", "meeting_gaps", "speakers", "transcript_edits_detached"];
    let mut out = Vec::new();
    for t in tables {
        let cols: Vec<String> = sqlx::query_scalar(&format!("SELECT name FROM pragma_table_info('{t}')")).fetch_all(pool).await.unwrap();
        let expr = cols.iter().map(|c| format!("quote(\"{c}\")")).collect::<Vec<_>>().join(" || '|' || ");
        out.push((t.to_string(), sqlx::query_scalar(&format!("SELECT {expr} FROM {t} ORDER BY 1")).fetch_all(pool).await.unwrap()));
    }
    // meetings: every column but origin_device_id, which reading a meeting for sync sets once.
    let cols: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('meetings') WHERE name != 'origin_device_id'").fetch_all(pool).await.unwrap();
    let expr = cols.iter().map(|c| format!("quote(\"{c}\")")).collect::<Vec<_>>().join(" || '|' || ");
    out.push(("meetings".into(), sqlx::query_scalar(&format!("SELECT {expr} FROM meetings ORDER BY 1")).fetch_all(pool).await.unwrap()));
    out
}

#[tokio::test]
async fn the_reconcile_pass_runs_in_bounded_batches_and_can_be_stopped_and_resumed() {
    let limits = ReconcileLimits { meetings_per_batch: 3, pause: Duration::ZERO };
    // The reference: one uninterrupted pass over 10 meetings (each device on its own account: a second device
    // of one account would need the recovery code).
    let (ref_pool, ref_engine) = small_dev(&MemoryService::new(), "ref", limits).await;
    seed_scale(&ref_pool, 10, 30).await;
    enable_engine(&ref_engine).await;
    let all = ref_engine.reconcile_pass(None).await.unwrap();
    assert_eq!((all.meetings, all.batches, all.interrupted), (10, 4, false), "10 meetings in batches of 3");

    // The same database, stopped after two batches and then resumed.
    let (pool, engine) = small_dev(&MemoryService::new(), "x", limits).await;
    seed_scale(&pool, 10, 30).await;
    enable_engine(&engine).await;
    let part = engine.reconcile_pass(Some(2)).await.unwrap();
    assert_eq!((part.meetings, part.batches, part.interrupted), (6, 2, true));
    assert_eq!(count(&pool, "SELECT COUNT(DISTINCT meeting_id) FROM sync_dirty").await, 4, "what was not reached is still marked");
    let rest = engine.reconcile_pass(None).await.unwrap();
    assert_eq!((rest.meetings, rest.interrupted), (4, false));
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sync_dirty").await, 0);
    // Stopped or not, the same objects are queued.
    // (Tag ids are random per device, so tags are compared by count.)
    let strip = |v: Vec<(String, String, String)>| v.into_iter().filter(|r| r.0 != "tag").collect::<Vec<_>>();
    assert_eq!(strip(journal_set(&pool).await), strip(journal_set(&ref_pool).await));

    // The stop flag does the same between batches, and a run that was told to stop says so.
    let (p3, e3) = small_dev(&MemoryService::new(), "y", limits).await;
    seed_scale(&p3, 6, 10).await;
    enable_engine(&e3).await;
    e3.interrupt();
    let none = e3.reconcile_pass(None).await.unwrap();
    assert_eq!((none.batches, none.interrupted), (0, true));
    assert_eq!(count(&p3, "SELECT COUNT(DISTINCT meeting_id) FROM sync_dirty").await, 6);
}

async fn enable_engine(e: &Engine) {
    e.set_history_options(true).await.unwrap();
    let opts = EnableOptions { history: HistoryChoice::Everything, wifi_only_backfill: false, recovery_code: None };
    e.enable(opts).await.unwrap();
}

#[tokio::test]
async fn the_reconcile_pass_changes_no_data_and_a_second_pass_finds_nothing() {
    let svc = MemoryService::new();
    let (pool, engine) = small_dev(&svc, "a", ReconcileLimits { meetings_per_batch: 4, pause: Duration::ZERO }).await;
    seed_scale(&pool, 12, 50).await;
    let before = data_snapshot(&pool).await;
    enable_engine(&engine).await;
    let first = engine.reconcile_pass(None).await.unwrap();
    assert!(first.journaled > 0);
    assert_eq!(data_snapshot(&pool).await, before, "reading and journaling touched no row a person made");
    let second = engine.reconcile_pass(None).await.unwrap();
    assert_eq!((second.meetings, second.journaled), (0, 0));
    // Turning sync off puts the database back as it was: no trigger, no mark.
    engine.disable(false).await.unwrap();
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'sync%'").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sync_dirty").await, 0);
    assert_eq!(data_snapshot(&pool).await, before);
}

#[tokio::test]
async fn only_what_changed_is_read_and_a_write_path_nobody_journaled_is_still_noticed() {
    let svc = MemoryService::new();
    let (pool, engine) = small_dev(&svc, "a", ReconcileLimits::default()).await;
    seed_scale(&pool, 8, 10).await;
    enable_engine(&engine).await;
    engine.reconcile_pass(None).await.unwrap();
    // Push everything so the base is current.
    for _ in 0..5 {
        engine.run_once(RunOptions::default()).await;
    }
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sync_journal WHERE dirty = 1").await, 0);

    // A raw write, as the recording save or the Watch import does it: no journal call anywhere.
    sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration) VALUES ('late', 'meeting-00003', 'added after the fact', '00:00', 999.0, 1000.0, 1.0)").execute(&pool).await.unwrap();
    sqlx::query("UPDATE meetings SET title = 'Renamed by a path nobody journaled' WHERE id = 'meeting-00005'").execute(&pool).await.unwrap();
    sqlx::query("UPDATE speakers SET display_name = 'Renamed Person' WHERE id = 'spk-1'").execute(&pool).await.unwrap();
    let stats = engine.reconcile_pass(None).await.unwrap();
    assert!(stats.meetings >= 2 && stats.meetings <= 8, "{stats:?}");
    let queued = journal_set(&pool).await;
    assert!(queued.iter().any(|(k, id, _)| k == "lines" && id == "meeting-00003/lines/0"), "{queued:?}");
    assert!(queued.iter().any(|(k, id, _)| k == "meeting" && id == "meeting-00005"), "{queued:?}");
    // A speaker rename reaches every meeting where that voice speaks.
    assert!(queued.iter().filter(|(k, _, _)| k == "lines").count() >= 5, "{queued:?}");
    // An untouched meeting's objects were never read: its meeting object is not queued.
    assert!(!queued.iter().any(|(k, id, _)| k == "meeting" && id == "meeting-00001"), "{queued:?}");
}

#[tokio::test]
async fn every_table_the_objects_read_is_watched() {
    // The tables objects.rs selects from, found in its source. Each must have triggers (or be handled by
    // name, below), so a table added to a synced object cannot be forgotten by the reconcile pass.
    let src = include_str!("objects.rs");
    let re = regex::Regex::new(r"(?i)\b(?:FROM|JOIN|INTO|UPDATE)\s+([a-z_]+)").unwrap();
    let mut tables: std::collections::BTreeSet<String> = re.captures_iter(src).map(|c| c[1].to_lowercase()).collect();
    for noise in ["sync_other_versions", "sync_chunk_lines", "sync_tag_alias", "sync_meetings", "sync_retired_lines", "sync_lines_gen", "transcript_chunks", "set", "the", "a", "what", "this"] {
        tables.remove(noise);
    }
    // `tags` are reconciled by name every pass (few), and the speakers' names have their own trigger.
    let watched: std::collections::BTreeSet<String> = super::dirty::watched_tables().into_iter().map(str::to_string).chain(["tags".to_string()]).collect();
    let missing: Vec<&String> = tables.iter().filter(|t| !watched.contains(*t)).collect();
    assert!(missing.is_empty(), "objects.rs reads tables the reconcile pass does not watch: {missing:?}");
}

#[tokio::test]
async fn each_watched_table_marks_its_meeting_on_insert_update_and_delete() {
    let svc = MemoryService::new();
    let (pool, engine) = small_dev(&svc, "a", ReconcileLimits::default()).await;
    seed_scale(&pool, 2, 3).await;
    enable_engine(&engine).await;
    engine.reconcile_pass(None).await.unwrap();
    let marked = |pool: SqlitePool| async move {
        let rows: Vec<(String, String)> = sqlx::query_as("SELECT meeting_id, grp FROM sync_dirty ORDER BY 1, 2").fetch_all(&pool).await.unwrap();
        sqlx::query("DELETE FROM sync_dirty").execute(&pool).await.unwrap();
        rows
    };
    let m = "meeting-00000";
    let cases: Vec<(&str, &str, &str)> = vec![
        ("INSERT INTO meeting_typed_notes (id, meeting_id, t, text, created_at) VALUES ('nn', 'meeting-00000', 1.0, 'x', 'c')", "typed", "insert"),
        ("UPDATE meeting_typed_notes SET text = 'y' WHERE id = 'nn'", "typed", "update"),
        ("DELETE FROM meeting_typed_notes WHERE id = 'nn'", "typed", "delete"),
        ("INSERT INTO outcome_ticks (meeting_id, item_key, done_at) VALUES ('meeting-00000', 'k9', 'c')", "ticks", "insert"),
        ("DELETE FROM outcome_ticks WHERE item_key = 'k9'", "ticks", "delete"),
        ("UPDATE summary_processes SET result = '{}' WHERE meeting_id = 'meeting-00000'", "outcome", "update"),
        ("INSERT INTO quotes (id, meeting_id, line_id, start_seconds, end_seconds, speaker_name, text, created_at) VALUES ('qq', 'meeting-00000', NULL, 0, 1, 'x', 'y', 'c')", "quotes", "insert"),
        ("DELETE FROM quotes WHERE id = 'qq'", "quotes", "delete"),
        ("INSERT INTO meeting_markers (id, meeting_id, t, created_at) VALUES ('mm', 'meeting-00000', 1.0, 'c')", "markers", "insert"),
        ("INSERT INTO meeting_gaps (id, meeting_id, t, duration, reason, created_at) VALUES ('gg', 'meeting-00000', 1.0, 1.0, 'r', 'c')", "gaps", "insert"),
        ("INSERT INTO transcript_edits (meeting_id, line_id, text, created_at) VALUES ('meeting-00000', 'transcript-00000-00001', 'z', 'c')", "edits", "insert"),
        ("UPDATE transcripts SET transcript = 'q' WHERE id = 'transcript-00000-00001'", "lines", "update"),
        ("UPDATE meetings SET title = 'T' WHERE id = 'meeting-00000'", "meeting", "update"),
    ];
    marked(pool.clone()).await;
    for (sql, group, what) in cases {
        sqlx::query(sql).execute(&pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
        let got = marked(pool.clone()).await;
        assert!(got.contains(&(m.to_string(), group.to_string())), "{what} on {group}: {got:?}");
    }
    // A delete of a line marks the lines and the length of the meeting.
    sqlx::query("DELETE FROM transcripts WHERE id = 'transcript-00000-00002'").execute(&pool).await.unwrap();
    let got = marked(pool.clone()).await;
    assert!(got.contains(&(m.to_string(), "lines".into())) && got.contains(&(m.to_string(), "meeting".into())), "{got:?}");
}
