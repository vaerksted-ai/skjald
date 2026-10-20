//! Sync (T-28): enable and disable, status, run-once, the recovery code, devices.
//!
//! Everything here is `skjald_core::sync`; no behaviour lives in this file. **Sync is off** unless the
//! person turns it on with [`SkjaldCore::sync_enable`], and nothing in the app calls that yet: there is no
//! switch in the UI. What only the phone can do is Swift's, through one foreign trait registered once at
//! launch:
//!
//! - [`SyncKeyStore`]: where the data key lives (an iCloud Keychain item,
//!   `kSecAttrSynchronizable = true`). Without one, sync cannot be enabled.
//!
//! Errors carry a stable `code` (`SyncError::code`) next to the sentence, so Swift can branch on
//! `sync_frozen`, `needs_key`, `quota_bytes`, `device_revoked` and the rest without parsing text.

use crate::SkjaldCore;
use skjald_core::sync::crypto::{DataKey, KeyStore, KeyStoreError};
use skjald_core::sync::engine::{Engine, EngineConfig, EnableOptions, EnableOutcome, HistoryChoice, RunOptions};
use skjald_core::sync::error::SyncError;
use skjald_core::sync::transport_http::HttpTransport;
use std::sync::{Arc, RwLock};

// ---------------------------------------------------------------------------------------------
// Errors and records
// ---------------------------------------------------------------------------------------------

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SyncFfiError {
    #[error("{message}")]
    Sync { code: String, message: String },
}

impl From<SyncError> for SyncFfiError {
    fn from(e: SyncError) -> Self {
        SyncFfiError::Sync { code: e.code().to_string(), message: e.to_string() }
    }
}

fn unconfigured(what: &str) -> SyncFfiError {
    SyncFfiError::Sync { code: "not_configured".into(), message: format!("Sync is not set up in this build: {what}.") }
}

/// A key as the Keychain keeps it: 32 bytes and the id records carry.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncKey {
    pub id: u32,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncStatusView {
    pub enabled: bool,
    /// `signed_out`, `frozen`, `revoked`, `erased` or `needs_key` when sync is paused for that reason.
    pub paused: Option<String>,
    /// RFC3339.
    pub last_synced_at: Option<String>,
    pub pending_changes: u64,
    /// Changes the service keeps refusing; they stay queued.
    pub failed_changes: u64,
    /// Devices on the account, as of the last run.
    pub devices: u64,
    /// Hours of meeting in sync, and the plan's hours (0 when unknown).
    pub hours_used: f64,
    pub hours_cap: Option<u64>,
    /// Hours of meeting waiting because the plan's hours are used up ("12 hours over your 200").
    pub hours_over: f64,
    pub held_back_meetings: u64,
    pub needs_key_records: u64,
    pub newer_version_records: u64,
    /// `new`, `30d` or `all`.
    pub history: Option<String>,
    pub error_code: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncEnableResult {
    pub enabled: bool,
    /// The account has synced data and this device has no key: ask for the recovery code, enable again.
    pub needs_recovery_code: bool,
    /// Set only on the first device. Show it once.
    pub new_recovery_code: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncRunView {
    pub pulled: u64,
    pub pushed: u64,
    pub applied: u64,
    pub deleted: u64,
    pub restored: u64,
    pub kept_by_hold: u64,
    pub held_back_by_cap: u64,
    pub error_code: Option<String>,
    pub error: Option<String>,
    /// Another run was already going.
    pub busy: bool,
    /// The run was cut short by the time it was given (background); the next one continues.
    pub timed_out: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncDeviceView {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub last_seen_at: Option<String>,
    pub current: bool,
}

/// What Home and the session screen need to know about one meeting, from this device's own records.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncMeetingMark {
    pub meeting_id: String,
    /// The service has acknowledged the meeting and nothing of it waits to be sent.
    pub synced: bool,
    /// The sync device id of the device that recorded it, set only when that is not this one.
    pub origin_device_id: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncHistoryPreview {
    pub meetings: u64,
    pub hours: f64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncOtherVersion {
    /// The clock of the write that made this text.
    pub hlc: String,
    pub text: String,
}

// ---------------------------------------------------------------------------------------------
// The key store (Swift)
// ---------------------------------------------------------------------------------------------

/// Implemented in Swift over the iCloud Keychain.
#[uniffi::export(with_foreign)]
pub trait SyncKeyStore: Send + Sync {
    /// False while the Keychain cannot be read (locked, no access): the engine then reports `needs_key`
    /// instead of mistaking it for "no key".
    fn available(&self) -> bool;
    fn get_key(&self, account_id: String, key_id: u32) -> Option<SyncKey>;
    /// The key new records are encrypted with: the one most recently stored.
    fn current_key(&self, account_id: String) -> Option<SyncKey>;
    /// Stores a key; false if the Keychain refused.
    fn put_key(&self, account_id: String, key: SyncKey) -> bool;
    /// Forgets every key of the account; false if the Keychain refused.
    fn remove_keys(&self, account_id: String) -> bool;
}

struct ForeignKeys(Arc<dyn SyncKeyStore>);

fn data_key(k: SyncKey) -> Result<DataKey, KeyStoreError> {
    let bytes: [u8; 32] = k.bytes.try_into().map_err(|_| KeyStoreError("the stored key is not 32 bytes".into()))?;
    Ok(DataKey::from_bytes(k.id, bytes))
}

impl KeyStore for ForeignKeys {
    fn get(&self, account_id: &str, key_id: u32) -> Result<Option<DataKey>, KeyStoreError> {
        if !self.0.available() {
            return Err(KeyStoreError("the Keychain is not available".into()));
        }
        self.0.get_key(account_id.to_string(), key_id).map(data_key).transpose()
    }
    fn current(&self, account_id: &str) -> Result<Option<DataKey>, KeyStoreError> {
        if !self.0.available() {
            return Err(KeyStoreError("the Keychain is not available".into()));
        }
        self.0.current_key(account_id.to_string()).map(data_key).transpose()
    }
    fn put(&self, account_id: &str, key: &DataKey) -> Result<(), KeyStoreError> {
        let stored = SyncKey { id: key.id(), bytes: key.to_bytes().to_vec() };
        if self.0.put_key(account_id.to_string(), stored) {
            Ok(())
        } else {
            Err(KeyStoreError("the Keychain refused the key".into()))
        }
    }
    fn remove_all(&self, account_id: &str) -> Result<(), KeyStoreError> {
        if self.0.remove_keys(account_id.to_string()) {
            Ok(())
        } else {
            Err(KeyStoreError("the Keychain refused".into()))
        }
    }
}

static KEY_STORE: RwLock<Option<Arc<dyn KeyStore>>> = RwLock::new(None);
static CONFIG: RwLock<Option<EngineConfig>> = RwLock::new(None);

/// Registers (or, with `None`, removes) the Keychain-backed key store. Call once at launch, before
/// anything else in this file.
#[uniffi::export]
pub fn sync_set_key_store(store: Option<Arc<dyn SyncKeyStore>>) {
    *KEY_STORE.write().unwrap() = store.map(|s| Arc::new(ForeignKeys(s)) as Arc<dyn KeyStore>);
}

/// What this install is called in the device list, and where meetings deleted elsewhere may remove
/// their folders from. Call once at launch. `platform` is `ios`, `ipados`, `macos` or `windows`.
#[uniffi::export]
pub fn sync_configure(device_name: String, platform: String, app_version: String, recordings_roots: Vec<String>) {
    *CONFIG.write().unwrap() = Some(EngineConfig {
        device_name,
        platform,
        app_version,
        recordings_roots: recordings_roots.into_iter().map(Into::into).collect(),
    });
}

/// The wider choices (`30d`, `all`) are unreachable unless the host switched the history options on
/// (`sync_set_history_options`, off by default): a meeting recorded before sync was turned on never leaves.
async fn history(engine: &Engine, choice: &str) -> Result<HistoryChoice, SyncFfiError> {
    let parsed = HistoryChoice::parse(choice).ok_or_else(|| SyncFfiError::Sync { code: "bad_request".into(), message: "history is new, 30d or all".into() })?;
    if parsed != HistoryChoice::NewOnly && !engine.history_options().await {
        return Err(SyncFfiError::from(skjald_core::sync::error::SyncError::HistoryDisabled));
    }
    Ok(parsed)
}

impl SkjaldCore {
    fn sync_engine(&self) -> Result<Arc<Engine>, SyncFfiError> {
        let mut slot = self.sync_engine.lock().unwrap();
        if let Some(e) = slot.as_ref() {
            return Ok(e.clone());
        }
        let keys = KEY_STORE.read().unwrap().clone().ok_or_else(|| unconfigured("sync_set_key_store was not called"))?;
        let cfg = CONFIG.read().unwrap().clone().unwrap_or_default();
        let engine = Arc::new(Engine::new(self.pool.clone(), Arc::new(HttpTransport::new(self.pool.clone())), keys, cfg));
        *slot = Some(engine.clone());
        Ok(engine)
    }
}

fn run_view(r: skjald_core::sync::engine::RunReport, timed_out: bool) -> SyncRunView {
    SyncRunView {
        pulled: r.pulled as u64,
        pushed: r.pushed as u64,
        applied: r.apply.applied as u64,
        deleted: r.apply.deleted as u64,
        restored: r.apply.restored as u64,
        kept_by_hold: r.apply.kept_by_hold as u64,
        held_back_by_cap: r.held_back_by_cap as u64,
        error_code: r.error.as_ref().map(|e| e.code().to_string()),
        error: r.error.as_ref().map(|e| e.to_string()),
        busy: r.busy,
        timed_out,
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Where sync stands, from this device's own records (no network). Never fails: without a key
    /// store or on a database error it says sync is off.
    pub async fn sync_status(&self) -> SyncStatusView {
        let off = SyncStatusView {
            enabled: false,
            paused: None,
            last_synced_at: None,
            pending_changes: 0,
            failed_changes: 0,
            devices: 0,
            hours_used: 0.0,
            hours_cap: None,
            hours_over: 0.0,
            held_back_meetings: 0,
            needs_key_records: 0,
            newer_version_records: 0,
            history: None,
            error_code: None,
            error: None,
        };
        // Reading the status must not need the key store: sync that was never enabled has none.
        let status = match self.sync_engine() {
            Ok(engine) => engine.status().await,
            Err(_) => {
                let keys: Arc<dyn KeyStore> = Arc::new(skjald_core::sync::crypto::MemoryKeyStore::new());
                let engine = Engine::new(self.pool.clone(), Arc::new(HttpTransport::new(self.pool.clone())), keys, EngineConfig::default());
                engine.status().await
            }
        };
        match status {
            Ok(s) => SyncStatusView {
                enabled: s.enabled,
                paused: s.paused,
                last_synced_at: s.last_synced_at,
                pending_changes: s.pending_changes.max(0) as u64,
                failed_changes: s.failed_changes.max(0) as u64,
                devices: s.devices.max(0) as u64,
                hours_used: s.hours_used,
                hours_cap: s.hours_cap.map(|h| h.max(0) as u64),
                hours_over: s.hours_over,
                held_back_meetings: s.held_back_meetings.max(0) as u64,
                needs_key_records: s.needs_key_records.max(0) as u64,
                newer_version_records: s.newer_version_records.max(0) as u64,
                history: s.history,
                error_code: s.last_error_code,
                error: s.last_error,
            },
            Err(_) => off,
        }
    }

    /// Turns sync on for this device. `history` is `new`, `30d` (the default the question offers) or
    /// `all`. On the first device the result carries the recovery code: show it once. On a device that
    /// has no key yet the result says `needs_recovery_code`; ask for it and call again with it.
    pub async fn sync_enable(&self, history_choice: String, wifi_only_backfill: bool, recovery_code: Option<String>) -> Result<SyncEnableResult, SyncFfiError> {
        let engine = self.sync_engine()?;
        let outcome = engine
            .enable(EnableOptions { history: history(&engine, &history_choice).await?, wifi_only_backfill, recovery_code })
            .await?;
        Ok(match outcome {
            EnableOutcome::Enabled { new_recovery_code } => SyncEnableResult { enabled: true, needs_recovery_code: false, new_recovery_code },
            EnableOutcome::NeedsRecoveryCode => SyncEnableResult { enabled: false, needs_recovery_code: true, new_recovery_code: None },
        })
    }

    /// Turns sync off here. Local data is never touched. With `delete_synced_copy` the service's copy is
    /// erased first (the other devices find out and stop syncing; they keep their local data), and if
    /// that fails nothing changes.
    pub async fn sync_disable(&self, delete_synced_copy: bool) -> Result<(), SyncFfiError> {
        Ok(self.sync_engine()?.disable(delete_synced_copy).await?)
    }

    /// "Delete my synced copy": the same as turning off with the copy deleted.
    pub async fn sync_delete_my_synced_copy(&self) -> Result<(), SyncFfiError> {
        self.sync_disable(true).await
    }

    /// One sync pass: pull, apply, push. `metered` is true on cellular, which holds the first upload of
    /// history back when the person chose Wi-Fi only. Never an error: what stopped the run is in the view.
    pub async fn sync_now(&self, metered: bool) -> SyncRunView {
        match self.sync_engine() {
            Ok(engine) => run_view(engine.run_once(RunOptions { metered }).await, false),
            Err(e) => SyncRunView { pulled: 0, pushed: 0, applied: 0, deleted: 0, restored: 0, kept_by_hold: 0, held_back_by_cap: 0, error_code: Some("not_configured".into()), error: Some(e.to_string()), busy: false, timed_out: false },
        }
    }

    /// The entry point for a background task (BGAppRefreshTask, a silent push): one pass that gives up
    /// after `budget_seconds`. Giving up mid-way is safe: every step is one transaction, so the next
    /// pass continues where this one stopped.
    pub async fn sync_background(&self, metered: bool, budget_seconds: u32) -> SyncRunView {
        let engine = match self.sync_engine() {
            Ok(e) => e,
            Err(e) => return SyncRunView { pulled: 0, pushed: 0, applied: 0, deleted: 0, restored: 0, kept_by_hold: 0, held_back_by_cap: 0, error_code: Some("not_configured".into()), error: Some(e.to_string()), busy: false, timed_out: false },
        };
        match tokio::time::timeout(std::time::Duration::from_secs(budget_seconds.max(1) as u64), engine.run_once(RunOptions { metered })).await {
            Ok(report) => run_view(report, false),
            Err(_) => SyncRunView { pulled: 0, pushed: 0, applied: 0, deleted: 0, restored: 0, kept_by_hold: 0, held_back_by_cap: 0, error_code: None, error: None, busy: false, timed_out: true },
        }
    }

    /// Makes a new recovery code for this account's key (the old one stops working). Show it once.
    pub async fn sync_create_recovery_code(&self) -> Result<String, SyncFfiError> {
        Ok(self.sync_engine()?.create_recovery_code().await?)
    }

    /// Keeps the account's key on this device, opened with the recovery code. A typo is `bad_recovery_code`,
    /// a code that is not this account's is `wrong_recovery_code`.
    pub async fn sync_restore_with_code(&self, code: String) -> Result<(), SyncFfiError> {
        Ok(self.sync_engine()?.restore_with_code(&code).await?)
    }

    pub async fn sync_devices(&self) -> Result<Vec<SyncDeviceView>, SyncFfiError> {
        Ok(self
            .sync_engine()?
            .devices()
            .await?
            .into_iter()
            .map(|d| SyncDeviceView { id: d.id, name: d.name, platform: d.platform, last_seen_at: d.last_seen_at, current: d.current })
            .collect())
    }

    /// Removes another device from the account. Its synced data stays; it stops syncing.
    pub async fn sync_revoke_device(&self, device_id: String) -> Result<(), SyncFfiError> {
        Ok(self.sync_engine()?.revoke_device(&device_id).await?)
    }

    /// Meetings that came from another device or that the service has acknowledged. Empty (one `SELECT`)
    /// while sync is off, so Home and the session screen show nothing of sync unless it was turned on.
    pub async fn sync_meeting_marks(&self) -> Vec<SyncMeetingMark> {
        let Ok(mut conn) = self.pool.acquire().await else { return vec![] };
        if !skjald_core::sync::is_enabled(&mut conn).await {
            return vec![];
        }
        let Ok(me) = skjald_core::sync::device_id(&mut conn).await else { return vec![] };
        let rows: Vec<(String, Option<String>, Option<i64>)> = sqlx::query_as(
            "SELECT m.id, m.origin_device_id,
                    (SELECT 1 FROM sync_remote r WHERE r.kind = 'meeting' AND r.object_id = m.id AND r.deleted = 0)
             FROM meetings m
             WHERE (m.origin_device_id IS NOT NULL AND m.origin_device_id <> ?1)
                OR EXISTS (SELECT 1 FROM sync_remote r WHERE r.kind = 'meeting' AND r.object_id = m.id AND r.deleted = 0)",
        )
        .bind(&me)
        .fetch_all(&mut *conn)
        .await
        .unwrap_or_default();
        // A meeting with anything still waiting to be sent is not "synced" yet. Object ids start with the
        // meeting id (`meeting-<uuid>` or `meeting-<uuid>/lines/0`).
        let dirty: Vec<(String,)> = sqlx::query_as("SELECT object_id FROM sync_journal WHERE dirty = 1").fetch_all(&mut *conn).await.unwrap_or_default();
        let waiting: std::collections::HashSet<&str> = dirty.iter().map(|(o,)| o.split('/').next().unwrap_or(o.as_str())).collect();
        rows.into_iter()
            .map(|(id, origin, acked)| SyncMeetingMark {
                synced: acked.is_some() && !waiting.contains(id.as_str()),
                origin_device_id: origin.filter(|o| *o != me),
                meeting_id: id,
            })
            .collect()
    }

    /// How many meetings, and how many hours, a history choice (`new`, `30d`, `all`) would upload.
    pub async fn sync_history_preview(&self, history_choice: String) -> Result<SyncHistoryPreview, SyncFfiError> {
        let engine = self.sync_engine()?;
        let (meetings, hours) = engine.history_preview(history(&engine, &history_choice).await?).await?;
        Ok(SyncHistoryPreview { meetings: meetings.max(0) as u64, hours })
    }

    /// Widens the history window (never narrows it). The next run uploads what it now covers.
    pub async fn sync_extend_history(&self, history_choice: String) -> Result<(), SyncFfiError> {
        let engine = self.sync_engine()?;
        Ok(engine.extend_history(history(&engine, &history_choice).await?).await?)
    }

    /// Allows (or forbids again) the wider history choices. Off by default and off in every shipped build;
    /// the host calls it at launch with its `syncHistory` flag.
    pub async fn sync_set_history_options(&self, enabled: bool) -> Result<(), SyncFfiError> {
        Ok(self.sync_engine()?.set_history_options(enabled).await?)
    }

    /// The texts a note had before a concurrent edit on another device replaced it.
    pub async fn sync_other_versions(&self, note_id: String) -> Vec<SyncOtherVersion> {
        let Ok(mut conn) = self.pool.acquire().await else { return vec![] };
        skjald_core::sync::objects::other_versions(&mut conn, &note_id)
            .await
            .map(|m| m.into_iter().map(|(h, text)| SyncOtherVersion { hlc: h.to_string(), text }).collect())
            .unwrap_or_default()
    }

    /// Edits the text of a typed note; with sync on, a concurrent edit elsewhere is kept as another version.
    pub async fn sync_edit_typed_note(&self, note_id: String, text: String) -> Result<bool, crate::SkjaldError> {
        skjald_core::database::repositories::recording_extras::RecordingExtrasRepository::edit_note(&self.pool, &note_id, &text)
            .await
            .map_err(crate::SkjaldError::from_display)
    }
}

