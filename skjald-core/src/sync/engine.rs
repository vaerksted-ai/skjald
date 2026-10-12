//! The sync engine: enable, push, pull, apply, turn off. Docs/SYNC_DESIGN.md sections 5, 8, 9, 10.
//!
//! One [`Engine::run_once`] is: pull everything newer than the cursor into the inbox, apply it,
//! notice local changes no write path journaled (reconcile), push what is dirty in batches, and if the
//! service says someone got there first, pull and apply again. Every step is idempotent and each
//! database change is one transaction, so killing the process between any two steps and running again
//! converges to the same state. **Nothing in here deletes local data except [`apply`]'s stated rules**;
//! every error leaves everything where it was.
//!
//! The service never sees plaintext: a record is encrypted with [`crypto::seal`], bound to the account,
//! kind, object id and clock it is sent under.

use super::apply::{apply_inbox, ApplyConfig, ApplyReport};
use super::crypto::{self, DataKey, KeyStore, ObjectContext, RecoveryCode};
use super::dirty::{self, Dirty};
use super::doc::{base_of, differs, stamp, Doc};
use super::error::SyncError;
use super::hlc::Hlc;
use super::journal::{self, JournalEntry, ObjectKind, Op};
use super::objects::{self, id_is_syncable, Address, Sub};
use super::store;
use super::transport::*;
use super::{is_enabled, ENABLED_KEY};
use sqlx::{SqliteConnection, SqlitePool};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Records in one push (the service takes 100; a smaller batch keeps a retry cheap).
pub const PUSH_BATCH: usize = 50;
/// Ciphertext bytes in one push (the service takes 8 MiB).
pub const PUSH_BATCH_BYTES: usize = 6 * 1024 * 1024;
/// A record the service keeps refusing is left alone after this many tries (it stays queued).
pub const MAX_ATTEMPTS: i64 = 5;
const MAX_ROUNDS: usize = 4;

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// What the person sees in the device list ("Sebastian's iPhone").
    pub device_name: String,
    /// `ios`, `ipados`, `macos` or `windows`.
    pub platform: String,
    pub app_version: String,
    /// The recordings folders a meeting deleted elsewhere may be removed from here.
    pub recordings_roots: Vec<PathBuf>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig { device_name: "This device".into(), platform: "ios".into(), app_version: env!("CARGO_PKG_VERSION").into(), recordings_roots: vec![] }
    }
}

/// How much history the first enable uploads (asked once; the default is 30 days).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryChoice {
    NewOnly,
    Last30Days,
    Everything,
}

impl HistoryChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            HistoryChoice::NewOnly => "new",
            HistoryChoice::Last30Days => "30d",
            HistoryChoice::Everything => "all",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "new" => Some(HistoryChoice::NewOnly),
            "30d" => Some(HistoryChoice::Last30Days),
            "all" => Some(HistoryChoice::Everything),
            _ => None,
        }
    }
    /// Meetings created before this are not uploaded.
    pub fn cutoff(self, now: chrono::DateTime<chrono::Utc>) -> chrono::DateTime<chrono::Utc> {
        match self {
            HistoryChoice::NewOnly => now,
            HistoryChoice::Last30Days => now - chrono::Duration::days(30),
            HistoryChoice::Everything => chrono::DateTime::<chrono::Utc>::from_timestamp(0, 0).unwrap_or(now),
        }
    }
}

#[derive(Debug, Clone)]
pub struct EnableOptions {
    pub history: HistoryChoice,
    /// Hold the first upload of history back while the network is metered.
    pub wifi_only_backfill: bool,
    /// Needed on a device that has no copy of the key yet.
    pub recovery_code: Option<String>,
}

impl Default for EnableOptions {
    fn default() -> Self {
        EnableOptions { history: HistoryChoice::NewOnly, wifi_only_backfill: true, recovery_code: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnableOutcome {
    /// Sync is on. `new_recovery_code` is set only on the first device: show it once.
    Enabled { new_recovery_code: Option<String> },
    /// The account has synced data and this device has no key: ask for the recovery code and enable again.
    NeedsRecoveryCode,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RunOptions {
    /// The network is metered (cellular): with "Wi-Fi only" the first upload of history waits.
    pub metered: bool,
}

/// How the reconcile pass gives way to the rest of the app.
#[derive(Debug, Clone, Copy)]
pub struct ReconcileLimits {
    /// Meetings looked at per batch. A batch is read without holding a write lock, then written in one
    /// short transaction.
    pub meetings_per_batch: usize,
    /// Rest between batches, so a recording or a tap that wants to write is not queued behind a long run.
    pub pause: Duration,
}

impl Default for ReconcileLimits {
    fn default() -> Self {
        ReconcileLimits { meetings_per_batch: 4, pause: Duration::from_millis(2) }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconcileStats {
    pub meetings: usize,
    pub batches: usize,
    pub journaled: usize,
    /// Stopped early (by [`Engine::interrupt`] or a batch limit); the rest is still marked.
    pub interrupted: bool,
    /// The longest a write transaction of the pass was open, in milliseconds.
    pub longest_write_ms: u64,
    pub total_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunReport {
    pub pulled: usize,
    pub pushed: usize,
    pub superseded: usize,
    pub held_back_by_cap: usize,
    pub journaled_by_reconcile: usize,
    /// Meetings the reconcile pass looked at, and in how many batches (each batch is one short write
    /// transaction; between batches the engine gives way).
    pub reconcile_meetings: usize,
    pub reconcile_batches: usize,
    pub snapshots: usize,
    pub apply: ApplyReport,
    /// Why the run stopped early, if it did. Nothing was deleted.
    pub error: Option<SyncError>,
    /// Another run was already going.
    pub busy: bool,
    /// [`Engine::interrupt`] stopped the run between two batches. Nothing is lost: the marks that were
    /// not reached are still there.
    pub interrupted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SyncStatus {
    pub enabled: bool,
    /// `signed_out`, `frozen`, `revoked`, `erased`, `needs_key`: sync is paused for this reason.
    pub paused: Option<String>,
    pub last_synced_at: Option<String>,
    pub pending_changes: i64,
    /// Changes the service keeps refusing; they stay queued.
    pub failed_changes: i64,
    pub devices: i64,
    pub hours_used: f64,
    pub hours_cap: Option<i64>,
    /// Hours of meeting waiting because the plan's hours are used up.
    pub hours_over: f64,
    pub held_back_meetings: i64,
    pub needs_key_records: i64,
    pub newer_version_records: i64,
    pub history: Option<String>,
    pub last_error_code: Option<String>,
    pub last_error: Option<String>,
}

pub struct Engine {
    pool: SqlitePool,
    transport: Arc<dyn Transport>,
    keys: Arc<dyn KeyStore>,
    cfg: EngineConfig,
    run_lock: tokio::sync::Mutex<()>,
    limits: ReconcileLimits,
    stop: AtomicBool,
}

impl Engine {
    pub fn new(pool: SqlitePool, transport: Arc<dyn Transport>, keys: Arc<dyn KeyStore>, cfg: EngineConfig) -> Self {
        Engine { pool, transport, keys, cfg, run_lock: tokio::sync::Mutex::new(()), limits: ReconcileLimits::default(), stop: AtomicBool::new(false) }
    }

    /// Whether the wider history choices may be used (the host's second, off-by-default flag; see
    /// `SettingsFlags.syncHistory`). Off, a meeting that existed when sync was turned on never leaves the device.
    pub async fn set_history_options(&self, on: bool) -> Result<(), SyncError> {
        let mut c = self.pool.acquire().await?;
        store::set(&mut c, store::HISTORY_OPTIONS_KEY, if on { "true" } else { "false" }).await?;
        Ok(())
    }

    pub async fn history_options(&self) -> bool {
        match self.pool.acquire().await {
            Ok(mut c) => history_options_on(&mut c).await,
            Err(_) => false,
        }
    }

    pub fn with_reconcile_limits(mut self, limits: ReconcileLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Asks the run in flight to stop at the next batch boundary (the app is going to the background,
    /// a recording wants the disk). Safe at any time; the next run starts where this one stopped.
    pub fn interrupt(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    async fn setting(&self, key: &str) -> Result<Option<String>, SyncError> {
        let mut c = self.pool.acquire().await?;
        Ok(store::get(&mut c, key).await?)
    }

    async fn put_setting(&self, key: &str, value: &str) -> Result<(), SyncError> {
        let mut c = self.pool.acquire().await?;
        Ok(store::set(&mut c, key, value).await?)
    }

    pub async fn is_enabled(&self) -> bool {
        match self.pool.acquire().await {
            Ok(mut c) => is_enabled(&mut c).await,
            Err(_) => false,
        }
    }

    // ---- Enable ----------------------------------------------------------------------------

    /// Turns sync on for this device: registers it, finds or creates the data key, stores the choices.
    /// Uploading history happens in the first [`Engine::run_once`], so a kill here changes nothing
    /// that matters: enabling again continues.
    pub async fn enable(&self, opts: EnableOptions) -> Result<EnableOutcome, SyncError> {
        let account = self.transport.account_id().await?;
        let device = self.transport.register_device(&self.cfg.device_name, &self.cfg.platform, &self.cfg.app_version).await?;

        // First, so a device that was cut off by "delete my synced copy" can ask again: the service
        // refuses every other call from it until it has said it is turning sync on.
        self.transport.enable(&device.id).await?;

        let mut new_code = None;
        match self.transport.get_keyring(&device.id).await? {
            None => {
                // The first device of this account: make the key and the recovery code.
                let key = DataKey::generate(fresh_key_id())?;
                let code = RecoveryCode::generate()?;
                let blob = crypto::wrap_data_key(&account, &key, &code)?;
                self.transport.put_keyring(&device.id, &Keyring { version: 1, blobs: vec![(key.id().to_string(), blob)] }).await?;
                self.keys.put(&account, &key).map_err(|e| SyncError::Crypto(e.to_string()))?;
                new_code = Some(code.display().to_string());
            }
            Some(ring) => {
                if !self.holds_a_key_of(&account, &ring)? {
                    let Some(text) = opts.recovery_code.as_deref() else { return Ok(EnableOutcome::NeedsRecoveryCode) };
                    self.restore_key(&account, &ring, text)?;
                }
            }
        }

        let now = chrono::Utc::now();
        let mut conn = self.pool.acquire().await?;
        // Only meetings recorded from now on sync, unless the history options were switched on.
        let opts = EnableOptions { history: if history_options_on(&mut conn).await { opts.history } else { HistoryChoice::NewOnly }, ..opts };
        // Turning sync on again keeps the earlier (wider) history window.
        let wanted = opts.history.cutoff(now);
        let cutoff = match store::get(&mut conn, store::CUTOFF_KEY).await?.and_then(|c| chrono::DateTime::parse_from_rfc3339(&c).ok()) {
            Some(old) if old.with_timezone(&chrono::Utc) < wanted => old.with_timezone(&chrono::Utc),
            _ => wanted,
        };
        store::set(&mut conn, store::ACCOUNT_KEY, &account).await?;
        store::set(&mut conn, store::SERVER_DEVICE_KEY, &device.id).await?;
        store::set(&mut conn, store::HISTORY_KEY, opts.history.as_str()).await?;
        store::set(&mut conn, store::CUTOFF_KEY, &cutoff.to_rfc3339()).await?;
        store::set(&mut conn, store::WIFI_ONLY_KEY, if opts.wifi_only_backfill { "true" } else { "false" }).await?;
        if store::get(&mut conn, store::ENABLED_AT_KEY).await?.is_none() {
            store::set(&mut conn, store::ENABLED_AT_KEY, &now.to_rfc3339()).await?;
        }
        store::clear(&mut conn, store::PAUSED_KEY).await?;
        store::clear(&mut conn, store::LAST_ERROR_KEY).await?;
        super::write_setting(&mut conn, ENABLED_KEY, "true").await?;
        // From here on, writes mark what they change; everything already there is marked for the first look.
        dirty::install(&mut conn).await?;
        Ok(EnableOutcome::Enabled { new_recovery_code: new_code })
    }

    fn holds_a_key_of(&self, account: &str, ring: &Keyring) -> Result<bool, SyncError> {
        for (id, _) in &ring.blobs {
            if let Ok(n) = id.parse::<u32>() {
                if self.keys.get(account, n).map_err(|e| SyncError::Crypto(e.to_string()))?.is_some() {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Opens the keyring with a typed recovery code and keeps the key. A typo is reported before any
    /// work; a code that is well formed but wrong is [`SyncError::WrongRecoveryCode`].
    fn restore_key(&self, account: &str, ring: &Keyring, text: &str) -> Result<(), SyncError> {
        let code = RecoveryCode::parse(text)?;
        let mut opened = false;
        for (_, blob) in ring.blobs.iter().rev() {
            match crypto::unwrap_data_key(account, blob, &code) {
                Ok(key) => {
                    self.keys.put(account, &key).map_err(|e| SyncError::Crypto(e.to_string()))?;
                    opened = true;
                }
                Err(crypto::CryptoError::Authentication) => {}
                Err(e) => return Err(e.into()),
            }
        }
        if opened {
            Ok(())
        } else {
            Err(SyncError::WrongRecoveryCode)
        }
    }

    /// Makes a new recovery code for the key this device holds, replacing the one on the service.
    /// Show it once. The old code stops working.
    pub async fn create_recovery_code(&self) -> Result<String, SyncError> {
        let (account, device) = self.identity().await?;
        let key = self.keys.current(&account).map_err(|e| SyncError::Crypto(e.to_string()))?.ok_or(SyncError::NeedsKey)?;
        let code = RecoveryCode::generate()?;
        let blob = crypto::wrap_data_key(&account, &key, &code)?;
        self.transport.put_keyring(&device, &Keyring { version: 2, blobs: vec![(key.id().to_string(), blob)] }).await?;
        Ok(code.display().to_string())
    }

    /// Opens the keyring with the recovery code and keeps the key, on a device that is already enabled.
    pub async fn restore_with_code(&self, code: &str) -> Result<(), SyncError> {
        let (account, device) = self.identity().await?;
        let ring = self.transport.get_keyring(&device).await?.ok_or_else(|| SyncError::Other("There is no synced data on the service.".into()))?;
        self.restore_key(&account, &ring, code)?;
        let mut c = self.pool.acquire().await?;
        store::clear(&mut c, store::PAUSED_KEY).await?;
        Ok(())
    }

    async fn identity(&self) -> Result<(String, String), SyncError> {
        let mut c = self.pool.acquire().await?;
        let account = store::get(&mut c, store::ACCOUNT_KEY).await?.ok_or(SyncError::NotEnabled)?;
        let device = store::get(&mut c, store::SERVER_DEVICE_KEY).await?.ok_or(SyncError::NotEnabled)?;
        Ok((account, device))
    }

    /// Widens (never narrows) the history window: meetings from before the first choice start to sync.
    pub async fn extend_history(&self, choice: HistoryChoice) -> Result<(), SyncError> {
        let mut c = self.pool.acquire().await?;
        if choice != HistoryChoice::NewOnly && !history_options_on(&mut c).await {
            return Err(SyncError::HistoryDisabled);
        }
        let wanted = choice.cutoff(chrono::Utc::now());
        let keep = match store::get(&mut c, store::CUTOFF_KEY).await?.and_then(|c| chrono::DateTime::parse_from_rfc3339(&c).ok()) {
            Some(old) if old.with_timezone(&chrono::Utc) < wanted => old.with_timezone(&chrono::Utc),
            _ => wanted,
        };
        store::set(&mut c, store::CUTOFF_KEY, &keep.to_rfc3339()).await?;
        store::set(&mut c, store::HISTORY_KEY, choice.as_str()).await?;
        // Meetings the window used to leave out must be looked at now.
        dirty::mark_all(&mut c).await?;
        Ok(())
    }

    /// How many meetings, and how many hours of them, a history choice would upload (for the question).
    pub async fn history_preview(&self, choice: HistoryChoice) -> Result<(i64, f64), SyncError> {
        let mut c = self.pool.acquire().await?;
        if choice != HistoryChoice::NewOnly && !history_options_on(&mut c).await {
            return Err(SyncError::HistoryDisabled);
        }
        let cutoff = choice.cutoff(chrono::Utc::now());
        let ids = eligible_meetings(&mut c, Some(cutoff)).await?;
        let mut seconds = 0i64;
        for id in &ids {
            seconds += objects::duration_seconds(&mut c, id).await?;
        }
        Ok((ids.len() as i64, seconds as f64 / 3600.0))
    }

    // ---- Run -------------------------------------------------------------------------------

    /// One sync pass. Never panics and never returns an `Err`: what stopped it is in the report.
    pub async fn run_once(&self, opts: RunOptions) -> RunReport {
        let mut report = RunReport::default();
        let Ok(_guard) = self.run_lock.try_lock() else {
            report.busy = true;
            return report;
        };
        self.stop.store(false, Ordering::SeqCst);
        if let Err(e) = self.run_inner(opts, &mut report).await {
            self.note_error(&e).await;
            report.error = Some(e);
        } else if report.interrupted {
            // Not a completed sync: leave "last synced" alone.
        } else {
            let mut c = match self.pool.acquire().await {
                Ok(c) => c,
                Err(_) => return report,
            };
            let _ = store::set(&mut c, store::LAST_SYNCED_KEY, &chrono::Utc::now().to_rfc3339()).await;
            let _ = store::clear(&mut c, store::LAST_ERROR_KEY).await;
            let _ = store::clear(&mut c, store::PAUSED_KEY).await;
        }
        report
    }

    async fn note_error(&self, e: &SyncError) {
        let Ok(mut c) = self.pool.acquire().await else { return };
        let _ = store::set(&mut c, store::LAST_ERROR_KEY, &format!("{}\u{1f}{}", e.code(), e)).await;
        let pause = match e {
            SyncError::SignInRequired => Some("signed_out"),
            SyncError::Frozen { .. } | SyncError::NoPlan => Some("frozen"),
            SyncError::DeviceRevoked => Some("revoked"),
            SyncError::SyncErased => Some("erased"),
            SyncError::NeedsKey => Some("needs_key"),
            _ => None,
        };
        if let Some(p) = pause {
            let _ = store::set(&mut c, store::PAUSED_KEY, p).await;
        }
        if matches!(e, SyncError::SyncErased) {
            // The synced copy is gone. This device keeps everything it has, stops syncing and forgets
            // what it knew about the service, so turning sync on again uploads it afresh.
            let _ = self.stop_after_erase(&mut c).await;
        }
    }

    async fn stop_after_erase(&self, c: &mut SqliteConnection) -> Result<(), sqlx::Error> {
        super::write_setting(c, ENABLED_KEY, "false").await?;
        dirty::uninstall(c).await?;
        clear_remote_knowledge(c).await
    }

    async fn run_inner(&self, opts: RunOptions, report: &mut RunReport) -> Result<(), SyncError> {
        if !self.is_enabled().await {
            return Err(SyncError::NotEnabled);
        }
        let (stored_account, _) = self.identity().await?;
        let account = self.transport.account_id().await?;
        if account != stored_account {
            return Err(SyncError::Other("Sync was set up with another account. Turn it off here before using this one.".into()));
        }
        // The device belongs to the session: registering is idempotent and refreshes it after a sign-in.
        let device = self.transport.register_device(&self.cfg.device_name, &self.cfg.platform, &self.cfg.app_version).await?.id;
        self.put_setting(store::SERVER_DEVICE_KEY, &device).await?;
        let key = self.keys.current(&account).map_err(|e| SyncError::Crypto(e.to_string()))?.ok_or(SyncError::NeedsKey)?;

        let status = self.transport.status(&device).await?;
        {
            let mut c = self.pool.acquire().await?;
            match status.sync_hours {
                Some(h) => store::set(&mut c, store::HOURS_CAP_KEY, &h.to_string()).await?,
                None => store::clear(&mut c, store::HOURS_CAP_KEY).await?,
            }
            store::set(&mut c, "sync_device_count", &status.device_count.to_string()).await?;
        }

        // What changed here without a write path saying so is journaled BEFORE anything is pulled, so
        // its clock is no later than this run (a pulled delete cannot look older than an edit that was
        // really made before it).
        if self.reconcile(report).await?.interrupted {
            report.interrupted = true;
            return Ok(());
        }

        // Reading is allowed while frozen; writing is not, so pull first and report the freeze after.
        self.pull_all(&device, report).await?;
        self.apply(&account, report).await?;

        if status.frozen_until.is_some() && status.sync_hours.is_none() {
            return Err(SyncError::Frozen { frozen_until: status.frozen_until, export_until: status.export_until });
        }

        // Someone else got there first on some object: take their version, merge, and send again.
        for _ in 0..MAX_ROUNDS {
            if self.reconcile(report).await?.interrupted {
                report.interrupted = true;
                return Ok(());
            }
            let outcome = self.push_all(&device, &account, &key, opts, report).await?;
            if !outcome.superseded {
                break;
            }
            self.pull_all(&device, report).await?;
            self.apply(&account, report).await?;
        }
        Ok(())
    }

    async fn apply(&self, account: &str, report: &mut RunReport) -> Result<(), SyncError> {
        let cfg = ApplyConfig { keys: self.keys.as_ref(), account_id: account, roots: &self.cfg.recordings_roots };
        let r = apply_inbox(&self.pool, &cfg).await?;
        let a = &mut report.apply;
        a.applied += r.applied;
        a.deleted += r.deleted;
        a.restored += r.restored;
        a.kept_by_hold += r.kept_by_hold;
        a.skipped_evicted += r.skipped_evicted;
        a.parked = r.parked;
        a.needs_key = r.needs_key;
        a.future = r.future;
        a.corrupt = r.corrupt;
        a.repushed += r.repushed;
        Ok(())
    }

    // ---- Pull ------------------------------------------------------------------------------

    async fn pull_all(&self, device: &str, report: &mut RunReport) -> Result<(), SyncError> {
        let mut cursor = self.setting(store::CURSOR_KEY).await?.unwrap_or_else(|| "0".into());
        let mut restarted = false;
        loop {
            let page = self.transport.pull(device, &cursor, 200).await?;
            if page.snapshot_required {
                // The service no longer holds the history this cursor needs: start over and merge. The
                // local data is untouched, and an object this device has that the snapshot lacks is not
                // pushed back (it might be a compacted delete).
                if restarted || cursor == "0" {
                    return Err(SyncError::Service("the service asked for a snapshot twice".into()));
                }
                restarted = true;
                report.snapshots += 1;
                cursor = "0".into();
                self.put_setting(store::CURSOR_KEY, "0").await?;
                continue;
            }
            let mut tx = self.pool.begin().await?;
            for ch in &page.changes {
                if let Ok(h) = ch.hlc.parse::<Hlc>() {
                    journal::observe_hlc(&mut tx, h).await?;
                    let known = store::remote_get(&mut tx, &ch.kind, &ch.object_id).await?;
                    if known.is_some_and(|k| k.hlc >= h) {
                        continue; // our own record coming back, or one already applied
                    }
                }
                store::inbox_put(&mut tx, &ch.kind, &ch.object_id, &ch.hlc, ch.deleted, (!ch.deleted).then_some(&ch.ciphertext[..]), ch.seq).await?;
                report.pulled += 1;
            }
            store::set(&mut tx, store::CURSOR_KEY, &page.cursor).await?;
            tx.commit().await?;
            cursor = page.cursor;
            if !page.has_more {
                return Ok(());
            }
        }
    }

    // ---- Reconcile -------------------------------------------------------------------------

    /// Journals what changed in the local rows without a write path saying so (new recordings, imports,
    /// the Watch, anything added later) and gives every tag its stable id. This is also the first
    /// enable's backfill: it covers the meetings inside the history window.
    ///
    /// **Incremental and bounded.** Only the parts of meetings that the triggers in [`dirty`] marked are
    /// read, a few meetings at a time: each batch is read without any write lock and then journaled in
    /// one short transaction that also clears the marks it looked at (a mark that a write bumped
    /// meanwhile stays). The engine rests between batches and checks [`Engine::interrupt`], so it can
    /// be stopped at any point and resumed: what was not reached is still marked.
    async fn reconcile(&self, report: &mut RunReport) -> Result<ReconcileStats, SyncError> {
        let stats = self.reconcile_pass(None).await?;
        report.journaled_by_reconcile += stats.journaled;
        report.reconcile_meetings += stats.meetings;
        report.reconcile_batches += stats.batches;
        Ok(stats)
    }

    async fn write_batch(&self, plans: &[(Dirty, Vec<PlanItem>)]) -> Result<usize, SyncError> {
        let mut journaled = 0;
        let mut tx = self.pool.begin().await?;
        for (d, items) in plans {
            for item in items {
                if write_plan_item(&mut tx, item).await? {
                    journaled += 1;
                }
            }
            dirty::clear(&mut tx, d).await?;
        }
        tx.commit().await?;
        Ok(journaled)
    }

    /// One reconcile pass over what is marked. `max_batches` limits it (for tests and for a host that
    /// wants to spend a little time); the pass reports `interrupted` then.
    pub async fn reconcile_pass(&self, max_batches: Option<usize>) -> Result<ReconcileStats, SyncError> {
        let started = Instant::now();
        let mut stats = ReconcileStats::default();
        let (cutoff, enabled_at) = {
            let mut conn = self.pool.acquire().await?;
            dirty::install(&mut conn).await?;
            // The weekly full look: a net under the triggers, in the same bounded batches.
            let swept = store::get(&mut conn, store::LAST_SWEEP_KEY).await?.and_then(|c| parse_time(&c));
            let now = chrono::Utc::now();
            match swept {
                None => store::set(&mut conn, store::LAST_SWEEP_KEY, &now.to_rfc3339()).await?,
                Some(t) if now - t > chrono::Duration::days(dirty::SWEEP_EVERY_DAYS) => {
                    dirty::mark_all(&mut conn).await?;
                    store::set(&mut conn, store::LAST_SWEEP_KEY, &now.to_rfc3339()).await?;
                }
                _ => {}
            }
            let cutoff = window_cutoff(&mut conn).await?;
            let enabled_at = store::get(&mut conn, store::ENABLED_AT_KEY).await?.and_then(|c| parse_time(&c));
            (cutoff, enabled_at)
        };

        // Tags: few, and they are not part of any meeting.
        {
            let mut conn = self.pool.acquire().await?;
            let tags: Vec<String> = sqlx::query_scalar("SELECT name FROM tags").fetch_all(&mut *conn).await?;
            for name in tags {
                if let Some(id) = journal::ensure_tag_id(&mut conn, &name).await? {
                    if let Some(addr) = Address::parse("tag", &id) {
                        stats.journaled += reconcile_object(&mut conn, &addr, false).await? as usize;
                    }
                }
            }
        }

        let mut after = String::new();
        loop {
            if self.stop.load(Ordering::SeqCst) || max_batches.is_some_and(|m| stats.batches >= m) {
                stats.interrupted = true;
                break;
            }
            let batch = {
                let mut conn = self.pool.acquire().await?;
                dirty::take(&mut conn, &after, self.limits.meetings_per_batch.max(1)).await?
            };
            let Some(last) = batch.last() else { break };
            after = last.meeting_id.clone();

            // Read: no write lock held.
            let mut plans: Vec<(Dirty, Vec<PlanItem>)> = Vec::with_capacity(batch.len());
            for d in batch {
                let items = {
                    let mut conn = self.pool.acquire().await?;
                    plan_meeting(&mut conn, &d, cutoff, enabled_at).await?
                };
                plans.push((d, items));
                tokio::task::yield_now().await;
            }

            // Write: one short transaction for the batch. A busy database (a recording holding the write lock
            // longer than the connection waits) is waited out, not an error: the marks stay until it commits.
            let wrote = Instant::now();
            let mut attempt = 0;
            loop {
                match self.write_batch(&plans).await {
                    Ok(n) => {
                        stats.journaled += n;
                        stats.meetings += plans.len();
                        break;
                    }
                    Err(SyncError::Db(m)) if attempt < 8 && (m.contains("locked") || m.contains("busy")) => {
                        attempt += 1;
                        tokio::time::sleep(Duration::from_millis(50 * attempt)).await;
                    }
                    Err(e) => return Err(e),
                }
            }
            stats.longest_write_ms = stats.longest_write_ms.max(wrote.elapsed().as_millis() as u64);
            stats.batches += 1;

            // Give way.
            tokio::task::yield_now().await;
            if !self.limits.pause.is_zero() {
                tokio::time::sleep(self.limits.pause).await;
            }
        }
        stats.total_ms = started.elapsed().as_millis() as u64;
        Ok(stats)
    }

    // ---- Push ------------------------------------------------------------------------------

    async fn push_all(&self, device: &str, account: &str, key: &DataKey, opts: RunOptions, report: &mut RunReport) -> Result<PushOutcome, SyncError> {
        let wifi_only = self.setting(store::WIFI_ONLY_KEY).await?.as_deref() == Some("true");
        let skip_backfill = opts.metered && wifi_only;
        let mut outcome = PushOutcome::default();
        self.resume_held_back().await?;

        let entries = {
            let mut c = self.pool.acquire().await?;
            journal::list_dirty_opts(&mut c, 5000, skip_backfill).await?
        };
        let mut batch: Vec<(PushChange, Sent)> = Vec::new();
        let mut bytes = 0usize;
        let window = {
            let mut c = self.pool.acquire().await?;
            Window { cutoff: window_cutoff(&mut c).await?, history_on: history_options_on(&mut c).await, memo: Default::default() }
        };
        let mut window = window;
        for entry in entries {
            if entry.attempts >= MAX_ATTEMPTS {
                continue;
            }
            match self.prepare(&entry, account, key, report, &mut window).await? {
                Prepared::Send(change, sent) => {
                    bytes += change.ciphertext.len();
                    batch.push((change, sent));
                    if batch.len() >= PUSH_BATCH || bytes >= PUSH_BATCH_BYTES {
                        self.send_batch(device, &mut batch, &mut bytes, &mut outcome, report).await?;
                    }
                }
                Prepared::Nothing => {}
            }
        }
        self.send_batch(device, &mut batch, &mut bytes, &mut outcome, report).await?;
        if let Some(e) = outcome.fatal.take() {
            return Err(e);
        }
        Ok(outcome)
    }

    /// Whether the plan's hours allow this meeting to start syncing (the one that crosses the cap is
    /// allowed; the rest wait, nothing is deleted).
    async fn admit(&self, conn: &mut SqliteConnection, meeting: &str) -> Result<bool, SyncError> {
        match store::meeting_state(conn, meeting).await?.as_deref() {
            Some(store::STATE_SYNCED) => return Ok(true),
            Some(store::STATE_HELD_BACK) => return Ok(false),
            _ => {}
        }
        if store::remote_get(conn, "meeting", meeting).await?.is_some_and(|r| !r.deleted) {
            let d = objects::duration_seconds(conn, meeting).await? as f64;
            store::set_meeting_state(conn, meeting, store::STATE_SYNCED, Some(d)).await?;
            return Ok(true);
        }
        let duration = objects::duration_seconds(conn, meeting).await? as f64;
        let cap = store::get(conn, store::HOURS_CAP_KEY).await?.and_then(|c| c.parse::<f64>().ok());
        let used = store::synced_seconds(conn).await?;
        if cap.is_some_and(|hours| used >= hours * 3600.0) {
            store::set_meeting_state(conn, meeting, store::STATE_HELD_BACK, Some(duration)).await?;
            return Ok(false);
        }
        store::set_meeting_state(conn, meeting, store::STATE_SYNCED, Some(duration)).await?;
        Ok(true)
    }

    /// Meetings that were waiting for hours start syncing, oldest first, while there is room.
    async fn resume_held_back(&self) -> Result<(), SyncError> {
        let mut c = self.pool.acquire().await?;
        let cap = store::get(&mut c, store::HOURS_CAP_KEY).await?.and_then(|c| c.parse::<f64>().ok());
        let held: Vec<(String,)> = sqlx::query_as(
            "SELECT s.meeting_id FROM sync_meetings s LEFT JOIN meetings m ON m.id = s.meeting_id
             WHERE s.state = 'held_back' ORDER BY m.created_at, s.meeting_id",
        )
        .fetch_all(&mut *c)
        .await?;
        for (id,) in held {
            let used = store::synced_seconds(&mut c).await?;
            if cap.is_none_or(|hours| used < hours * 3600.0) {
                let d = objects::duration_seconds(&mut c, &id).await? as f64;
                store::set_meeting_state(&mut c, &id, store::STATE_SYNCED, Some(d)).await?;
            } else {
                break;
            }
        }
        Ok(())
    }

    async fn prepare(&self, entry: &JournalEntry, account: &str, key: &DataKey, report: &mut RunReport, window: &mut Window) -> Result<Prepared, SyncError> {
        let mut conn = self.pool.acquire().await?;
        let c = &mut *conn;
        let Some(addr) = Address::parse(&entry.kind, &entry.object_id) else { return clear_entry(c, entry).await };
        if !id_is_syncable(&entry.object_id) {
            return clear_entry(c, entry).await;
        }
        if let Some(m) = &addr.meeting_id {
            match store::meeting_state(c, m).await?.as_deref() {
                Some(store::STATE_EVICTED) | Some(store::STATE_DELETED_ELSEWHERE) => return clear_entry(c, entry).await,
                _ => {}
            }
            // Whatever queued it (a rename of an old meeting included): a meeting from before sync was turned
            // on is not sent, unless the service already holds it.
            if entry.op == Op::Upsert && !meeting_may_sync(c, m, window).await? {
                return clear_entry(c, entry).await;
            }
            if entry.op == Op::Upsert && !self.admit(c, m).await? {
                report.held_back_by_cap += 1;
                return Ok(Prepared::Nothing);
            }
        }
        if entry.op == Op::Delete {
            // A tombstone for something the service never held says nothing.
            if store::remote_get(c, &entry.kind, &entry.object_id).await?.is_none() {
                return clear_entry(c, entry).await;
            }
            return Ok(Prepared::Send(
                PushChange { object_id: entry.object_id.clone(), kind: entry.kind.clone(), hlc: entry.hlc.to_string(), deleted: true, ciphertext: vec![] },
                Sent { kind: entry.kind.clone(), object_id: entry.object_id.clone(), hlc: entry.hlc, doc: None, meeting_duration: None },
            ));
        }
        let Some(local) = objects::read_local(c, &addr).await? else { return clear_entry(c, entry).await };
        let base = store::base_load(c, &entry.kind, &entry.object_id).await?;
        let doc = stamp(&local, &base, entry.hlc);
        if doc.fields.is_empty() && doc.elems.is_empty() {
            return clear_entry(c, entry).await;
        }
        let hlc = entry.hlc.to_string();
        let ctx = ObjectContext { account_id: account, kind: &entry.kind, object_id: &entry.object_id, hlc: &hlc };
        let ciphertext = crypto::seal(key, &ctx, &doc.encode())?;
        let duration = if addr.sub == Sub::Meeting { doc.field("duration_seconds").and_then(|v| v.as_f64()) } else { None };
        Ok(Prepared::Send(
            PushChange { object_id: entry.object_id.clone(), kind: entry.kind.clone(), hlc, deleted: false, ciphertext },
            Sent { kind: entry.kind.clone(), object_id: entry.object_id.clone(), hlc: entry.hlc, doc: Some(doc), meeting_duration: duration },
        ))
    }

    async fn send_batch(&self, device: &str, batch: &mut Vec<(PushChange, Sent)>, bytes: &mut usize, outcome: &mut PushOutcome, report: &mut RunReport) -> Result<(), SyncError> {
        if batch.is_empty() {
            return Ok(());
        }
        let changes: Vec<PushChange> = batch.iter().map(|(c, _)| c.clone()).collect();
        let sent: Vec<Sent> = batch.drain(..).map(|(_, s)| s).collect();
        *bytes = 0;
        let response = match self.transport.push(device, &changes).await {
            Ok(r) => r,
            Err(TransportError::Http { status: 409, code, .. }) if code == "snapshot_required" => {
                // Behind a compaction: pull the snapshot, merge, then push again (next round).
                self.put_setting(store::CURSOR_KEY, "0").await?;
                report.snapshots += 1;
                outcome.superseded = true;
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        };
        for result in response.results {
            let Some(s) = sent.iter().find(|s| s.object_id == result.object_id && s.hlc.to_string() == result.hlc) else { continue };
            let mut tx = self.pool.begin().await?;
            match result.status {
                PushStatus::Accepted | PushStatus::Duplicate => {
                    self.acknowledge(&mut tx, s, result.seq.unwrap_or(0)).await?;
                    report.pushed += 1;
                }
                PushStatus::Superseded => {
                    outcome.superseded = true;
                    report.superseded += 1;
                }
                PushStatus::Rejected => {
                    let code = result.code.clone().unwrap_or_default();
                    sqlx::query("UPDATE sync_journal SET attempts = attempts + 1 WHERE kind = ? AND object_id = ?").bind(&s.kind).bind(&s.object_id).execute(&mut *tx).await?;
                    let err = match code.as_str() {
                        "quota_bytes" => Some(SyncError::QuotaBytes),
                        "quota_objects" => Some(SyncError::QuotaObjects),
                        "clock_ahead" => Some(SyncError::ClockAhead),
                        _ => None,
                    };
                    if let Some(e) = err {
                        // New work waits; nothing is dropped. One quiet line, said once.
                        outcome.fatal.get_or_insert(e);
                    }
                }
            }
            tx.commit().await?;
        }
        Ok(())
    }

    async fn acknowledge(&self, conn: &mut SqliteConnection, s: &Sent, seq: i64) -> Result<(), SyncError> {
        journal::mark_acknowledged(conn, &s.kind, &s.object_id, &s.hlc).await?;
        match &s.doc {
            Some(doc) => {
                store::remote_put(conn, &s.kind, &s.object_id, &s.hlc, false, seq).await?;
                store::base_store(conn, &s.kind, &s.object_id, &base_of(doc)).await?;
                if let Some(addr) = Address::parse(&s.kind, &s.object_id) {
                    if let (Sub::Lines(n), Some(m)) = (&addr.sub, &addr.meeting_id) {
                      if addr.gen == super::generation::current(conn, m).await? {
                        let ids: Vec<String> = doc.field("lines").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|l| l.get("id").and_then(|i| i.as_str()).map(str::to_string)).collect()).unwrap_or_default();
                        store::chunk_lines_replace(conn, m, *n, &ids).await?;
                      }
                    }
                    if addr.sub == Sub::Meeting {
                        store::set_meeting_state(conn, &s.object_id, store::STATE_SYNCED, s.meeting_duration).await?;
                    }
                }
            }
            None => {
                store::remote_put(conn, &s.kind, &s.object_id, &s.hlc, true, seq).await?;
                store::base_clear(conn, &s.kind, &s.object_id).await?;
                if s.kind == "meeting" {
                    store::forget_meeting(conn, &s.object_id, true).await?;
                    sqlx::query("DELETE FROM sync_meetings WHERE meeting_id = ?").bind(&s.object_id).execute(&mut *conn).await?;
                }
            }
        }
        Ok(())
    }

    // ---- Turn off, sign out, devices, status -----------------------------------------------

    /// Turns sync off on this device. With `delete_synced_copy` the service's copy is erased first
    /// (other devices find out and stop syncing; they keep their local data), and if that fails nothing
    /// is changed here. Without it the service keeps the copy, and this device keeps what it knows about
    /// it so turning sync on again does not download everything. Local data is never touched either way.
    pub async fn disable(&self, delete_synced_copy: bool) -> Result<(), SyncError> {
        if !self.is_enabled().await {
            return Ok(());
        }
        let (_, device) = self.identity().await?;
        if delete_synced_copy {
            self.transport.delete_data(&device).await?;
        } else {
            // Best effort: send what is waiting so a delete made just before turning off is not lost.
            let _ = self.run_once(RunOptions::default()).await;
        }
        let mut c = self.pool.acquire().await?;
        super::write_setting(&mut c, ENABLED_KEY, "false").await?;
        sqlx::query("DELETE FROM sync_journal").execute(&mut *c).await?;
        // Sync off means no trigger and no mark: a database that does not sync pays nothing.
        dirty::uninstall(&mut c).await?;
        if delete_synced_copy {
            clear_remote_knowledge(&mut c).await?;
        }
        for key in [store::PAUSED_KEY, store::LAST_ERROR_KEY] {
            store::clear(&mut c, key).await?;
        }
        Ok(())
    }

    pub async fn devices(&self) -> Result<Vec<RemoteDevice>, SyncError> {
        let (_, device) = self.identity().await?;
        Ok(self.transport.list_devices(&device).await?)
    }

    /// Removes another device from the account. Its synced data stays; it just stops syncing.
    pub async fn revoke_device(&self, target: &str) -> Result<(), SyncError> {
        let (_, device) = self.identity().await?;
        Ok(self.transport.revoke_device(&device, target).await?)
    }

    /// Forgets the data key of this account on this device (after the account is deleted, say).
    pub fn forget_keys(&self, account: &str) -> Result<(), SyncError> {
        self.keys.remove_all(account).map_err(|e| SyncError::Crypto(e.to_string()))
    }

    pub async fn status(&self) -> Result<SyncStatus, SyncError> {
        let mut c = self.pool.acquire().await?;
        let enabled = is_enabled(&mut c).await;
        let err = store::get(&mut c, store::LAST_ERROR_KEY).await?;
        let (code, msg) = match err.as_deref().and_then(|e| e.split_once('\u{1f}')) {
            Some((a, b)) => (Some(a.to_string()), Some(b.to_string())),
            None => (None, None),
        };
        let cap = store::get(&mut c, store::HOURS_CAP_KEY).await?.and_then(|c| c.parse::<i64>().ok());
        let used = store::synced_seconds(&mut c).await?;
        let held: Option<f64> = sqlx::query_scalar("SELECT SUM(duration_seconds) FROM sync_meetings WHERE state = 'held_back'").fetch_one(&mut *c).await?;
        let held_n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sync_meetings WHERE state = 'held_back'").fetch_one(&mut *c).await?;
        let counts = store::inbox_counts(&mut c).await?;
        let failed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sync_journal WHERE dirty = 1 AND attempts >= ?").bind(MAX_ATTEMPTS).fetch_one(&mut *c).await?;
        Ok(SyncStatus {
            enabled,
            paused: store::get(&mut c, store::PAUSED_KEY).await?,
            last_synced_at: store::get(&mut c, store::LAST_SYNCED_KEY).await?,
            pending_changes: journal::count_dirty(&mut c).await?,
            failed_changes: failed,
            devices: store::get(&mut c, "sync_device_count").await?.and_then(|d| d.parse().ok()).unwrap_or(0),
            hours_used: used / 3600.0,
            hours_cap: cap,
            hours_over: if cap.is_some() { held.unwrap_or(0.0) / 3600.0 } else { 0.0 },
            held_back_meetings: held_n,
            needs_key_records: counts.get("needs_key").copied().unwrap_or(0),
            newer_version_records: counts.get("future").copied().unwrap_or(0),
            history: store::get(&mut c, store::HISTORY_KEY).await?,
            last_error_code: code,
            last_error: msg,
        })
    }
}

#[derive(Default)]
struct PushOutcome {
    superseded: bool,
    fatal: Option<SyncError>,
}

struct Sent {
    kind: String,
    object_id: String,
    hlc: Hlc,
    doc: Option<Doc>,
    meeting_duration: Option<f64>,
}

enum Prepared {
    Send(PushChange, Sent),
    Nothing,
}

/// Nothing to say about this entry (it is for something that does not exist here, or is not synced):
/// it is acknowledged locally so it stops being dirty.
async fn clear_entry(c: &mut SqliteConnection, entry: &JournalEntry) -> Result<Prepared, SyncError> {
    journal::mark_acknowledged(c, &entry.kind, &entry.object_id, &entry.hlc).await?;
    Ok(Prepared::Nothing)
}

fn fresh_key_id() -> u32 {
    loop {
        let id: u32 = rand::random();
        if id != 0 {
            return id;
        }
    }
}

fn parse_time(s: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&chrono::Utc));
    }
    for fmt in ["%Y-%m-%d %H:%M:%S%.f%#z", "%Y-%m-%d %H:%M:%S%.f"] {
        if let Ok(d) = chrono::DateTime::parse_from_str(s, fmt) {
            return Some(d.with_timezone(&chrono::Utc));
        }
        if let Ok(d) = chrono::NaiveDateTime::parse_from_str(s, fmt) {
            return Some(d.and_utc());
        }
    }
    None
}

/// Meetings created at or after `cutoff` (all of them without one). A created time that cannot be read
/// counts as inside the window: data is never hidden from sync by a format.
async fn eligible_meetings(conn: &mut SqliteConnection, cutoff: Option<chrono::DateTime<chrono::Utc>>) -> Result<Vec<String>, SyncError> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, created_at FROM meetings ORDER BY created_at, id").fetch_all(conn).await?;
    Ok(rows.into_iter().filter(|(_, created)| match (parse_time(created), cutoff) {
        (Some(c), Some(cut)) => c >= cut,
        _ => true,
    }).map(|(id, _)| id).collect())
}

/// What the engine knew about the service. Local content is not touched.
async fn clear_remote_knowledge(c: &mut SqliteConnection) -> Result<(), sqlx::Error> {
    for sql in [
        "DELETE FROM sync_remote",
        "DELETE FROM sync_base",
        "DELETE FROM sync_inbox",
        "DELETE FROM sync_chunk_lines",
        "DELETE FROM sync_meetings",
        "DELETE FROM sync_tag_alias",
        "DELETE FROM sync_journal",
        "DELETE FROM sync_lines_gen",
        "DELETE FROM sync_retired_lines",
    ] {
        sqlx::query(sql).execute(&mut *c).await?;
    }
    store::clear(c, store::LAST_SWEEP_KEY).await?;
    store::clear(c, store::CURSOR_KEY).await
}

async fn history_options_on(c: &mut SqliteConnection) -> bool {
    matches!(store::get(c, store::HISTORY_OPTIONS_KEY).await, Ok(Some(v)) if v == "true")
}

/// Meetings created before this never leave the device. With the history options off it is never earlier
/// than the moment sync was turned on, whatever an earlier choice stored.
async fn window_cutoff(c: &mut SqliteConnection) -> Result<Option<chrono::DateTime<chrono::Utc>>, SyncError> {
    let stored = store::get(c, store::CUTOFF_KEY).await?.and_then(|v| parse_time(&v));
    if history_options_on(c).await {
        return Ok(stored);
    }
    let enabled = store::get(c, store::ENABLED_AT_KEY).await?.and_then(|v| parse_time(&v)).unwrap_or_else(chrono::Utc::now);
    Ok(Some(stored.map_or(enabled, |s| s.max(enabled))))
}

/// The history window as read once for a push, and what was decided per meeting.
struct Window {
    cutoff: Option<chrono::DateTime<chrono::Utc>>,
    history_on: bool,
    memo: std::collections::HashMap<String, bool>,
}

/// Whether this meeting is inside the history window, or already known to the service.
async fn meeting_may_sync(c: &mut SqliteConnection, meeting: &str, w: &mut Window) -> Result<bool, SyncError> {
    if let Some(v) = w.memo.get(meeting) {
        return Ok(*v);
    }
    let allowed = if store::remote_get(c, "meeting", meeting).await?.is_some_and(|r| !r.deleted) {
        true
    } else {
        match sqlx::query_scalar::<_, String>("SELECT created_at FROM meetings WHERE id = ?").bind(meeting).fetch_optional(&mut *c).await? {
            None => true, // nothing local to protect; the entry is handled as before
            Some(created) => match (parse_time(&created), w.cutoff) {
                (Some(t), Some(cut)) => t >= cut,
                _ => w.history_on,
            },
        }
    };
    w.memo.insert(meeting.to_string(), allowed);
    Ok(allowed)
}

/// Whether an object's rows say something the base does not and it is not queued already.
async fn object_needs_journal(conn: &mut SqliteConnection, addr: &Address) -> Result<bool, SyncError> {
    let dirty = sqlx::query_scalar::<_, i64>("SELECT dirty FROM sync_journal WHERE kind = ? AND object_id = ?")
        .bind(addr.kind.as_str())
        .bind(&addr.object_id)
        .fetch_optional(&mut *conn)
        .await?
        .unwrap_or(0)
        == 1;
    if dirty {
        return Ok(false);
    }
    // Deleted here (a delete record) and not restored: nothing to say.
    if journal::get_entry(conn, addr.kind.as_str(), &addr.object_id).await?.is_some_and(|e| e.op == Op::Delete) && objects::read_local(conn, addr).await?.is_none() {
        return Ok(false);
    }
    let Some(local) = objects::read_local(conn, addr).await? else { return Ok(false) };
    let base = store::base_load(conn, addr.kind.as_str(), &addr.object_id).await?;
    Ok(differs(&local, &base))
}

/// Journals one object if its rows say something the base does not and it is not queued already.
async fn reconcile_object(conn: &mut SqliteConnection, addr: &Address, backfill: bool) -> Result<bool, SyncError> {
    if !object_needs_journal(conn, addr).await? {
        return Ok(false);
    }
    write_plan_item(conn, &PlanItem::Upsert { addr: addr.clone(), backfill }).await
}

/// What the reconcile pass decided to journal for a meeting.
#[derive(Debug, Clone)]
enum PlanItem {
    Upsert { addr: Address, backfill: bool },
    Delete { kind: ObjectKind, object_id: String },
}

/// Writes one planned journal row. Checked again here because the plan was made without a lock: an
/// object that got queued meanwhile is left alone.
async fn write_plan_item(conn: &mut SqliteConnection, item: &PlanItem) -> Result<bool, SyncError> {
    match item {
        PlanItem::Upsert { addr, backfill } => {
            let queued = sqlx::query_scalar::<_, i64>("SELECT dirty FROM sync_journal WHERE kind = ? AND object_id = ?")
                .bind(addr.kind.as_str())
                .bind(&addr.object_id)
                .fetch_optional(&mut *conn)
                .await?
                .unwrap_or(0)
                == 1;
            if queued {
                return Ok(false);
            }
            if *backfill {
                journal::record_backfill(conn, addr.kind, &addr.object_id).await?;
            } else {
                journal::record_reconciled(conn, addr.kind, &addr.object_id).await?;
            }
            Ok(true)
        }
        PlanItem::Delete { kind, object_id } => {
            let queued = journal::get_entry(conn, kind.as_str(), object_id).await?.is_some_and(|e| e.op == Op::Delete);
            if queued {
                return Ok(false);
            }
            journal::record_delete(conn, *kind, object_id).await?;
            Ok(true)
        }
    }
}

/// Reads one meeting's marked parts and decides what to journal. Writes nothing the person would notice.
async fn plan_meeting(
    conn: &mut SqliteConnection,
    d: &Dirty,
    cutoff: Option<chrono::DateTime<chrono::Utc>>,
    enabled_at: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<Vec<PlanItem>, SyncError> {
    let meeting = d.meeting_id.as_str();
    let Some(created) = sqlx::query_scalar::<_, String>("SELECT created_at FROM meetings WHERE id = ?").bind(meeting).fetch_optional(&mut *conn).await? else {
        return Ok(vec![]); // gone (deleted, evicted): nothing to say
    };
    if matches!(store::meeting_state(conn, meeting).await?.as_deref(), Some(store::STATE_EVICTED) | Some(store::STATE_DELETED_ELSEWHERE)) {
        return Ok(vec![]);
    }
    // Inside the window, or a meeting the service already knows.
    let remote = store::remote_get(conn, "meeting", meeting).await?;
    let in_window = match (parse_time(&created), cutoff) {
        (Some(c), Some(cut)) => c >= cut,
        // A created time that cannot be read counts as inside only where history is on: otherwise it might
        // be a meeting from before sync was turned on, and that never leaves the device.
        _ => history_options_on(conn).await,
    };
    if !in_window && !remote.as_ref().is_some_and(|r| !r.deleted) {
        return Ok(vec![]);
    }
    // Meetings that existed before sync was turned on are the backfill.
    let backfill = match (parse_time(&created), enabled_at) {
        (Some(c), Some(e)) => c < e,
        _ => false,
    } && remote.is_none();

    let mut addrs: Vec<Address> = Vec::new();
    let mut push = |kind: &str, id: String| {
        if let Some(a) = Address::parse(kind, &id) {
            addrs.push(a);
        }
    };
    if d.has("meeting") {
        push("meeting", meeting.to_string());
    }
    if d.has("outcome") {
        push("outcome", journal::ids::outcome(meeting));
    }
    if d.has("ticks") {
        push("ticks", journal::ids::ticks(meeting));
    }
    if d.has("markers") {
        push("markers", journal::ids::markers(meeting));
    }
    if d.has("gaps") {
        push("gaps", journal::ids::gaps(meeting));
    }
    let gen = super::generation::current(conn, meeting).await?;
    let mut chunks = 0;
    if d.has("lines") {
        let lines = objects::line_count(conn, meeting).await?;
        chunks = super::generation::chunks_for(lines, gen.as_ref());
        for n in 0..chunks {
            push("lines", journal::ids::lines_gen(meeting, gen.as_ref(), n));
        }
    }
    if d.has("edits") {
        let edits: Vec<String> = sqlx::query_scalar("SELECT line_id FROM transcript_edits WHERE meeting_id = ?").bind(meeting).fetch_all(&mut *conn).await?;
        for l in edits {
            push("edits", journal::ids::edits(meeting, &l));
        }
    }
    if d.has("typed") {
        let typed: Vec<String> = sqlx::query_scalar("SELECT id FROM meeting_typed_notes WHERE meeting_id = ?").bind(meeting).fetch_all(&mut *conn).await?;
        for t in typed {
            push("typed", journal::ids::typed(meeting, &t));
        }
    }
    if d.has("quotes") {
        let quotes: Vec<String> = sqlx::query_scalar("SELECT id FROM quotes WHERE meeting_id = ?").bind(meeting).fetch_all(&mut *conn).await?;
        for q in quotes {
            push("quotes", journal::ids::quote(meeting, &q));
        }
    }
    let mut items = Vec::new();
    for addr in addrs {
        if object_needs_journal(conn, &addr).await? {
            items.push(PlanItem::Upsert { addr, backfill });
        }
    }
    if d.has("lines") {
        // A transcript that got shorter, or was transcribed again: the chunks the service holds that this
        // device's transcript no longer has are gone.
        let held: Vec<String> = sqlx::query_scalar("SELECT object_id FROM sync_remote WHERE kind = 'lines' AND deleted = 0 AND object_id LIKE ?1 || '/lines/%'")
            .bind(meeting)
            .fetch_all(&mut *conn)
            .await?;
        for object_id in held {
            if let Some(Address { sub: Sub::Lines(n), gen: g, .. }) = Address::parse("lines", &object_id) {
                if g != gen || n >= chunks {
                    let queued = journal::get_entry(conn, "lines", &object_id).await?.is_some_and(|e| e.op == Op::Delete);
                    if !queued {
                        items.push(PlanItem::Delete { kind: ObjectKind::Lines, object_id });
                    }
                }
            }
        }
    }
    Ok(items)
}
