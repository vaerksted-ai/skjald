//! The sync engine's core logic (vaerksted-auth-and-sync M4, design doc §9
//! "Sync engine logic"): recording local edits into the outbox, and applying
//! incoming blobs (from pull catch-up or the live WS stream) with per-field
//! last-write-wins.
//!
//! **Scope discipline (design doc):** only `title` (`meetings.title`) and
//! `notes` are synced in this pass. "Notes," despite the `meeting_notes`
//! table that exists in the schema, turned out to actually be the AI-summary
//! feature the UI calls "Meeting Notes" (see `summary/commands.rs`'s
//! `api_save_meeting_summary` and the "Always show notes editor" /
//! "Auto generate meeting notes" commit history) -- its content lives in
//! `summary_processes.result` (a JSON string: `{markdown, summary_json}`),
//! written by `SummaryProcessesRepository::update_meeting_summary`. The
//! `meeting_notes` table (`notes_markdown`/`notes_json` columns) has no
//! repository or command reading/writing it anywhere in this codebase --
//! dead schema from an earlier design, not the live notes feature. `tags`
//! does not exist as a concept anywhere in the current schema, so per the
//! design doc's explicit scope note ("if not, skip it, don't invent one"),
//! it is not synced. Transcript content sync is out of scope per the design
//! doc ("bonus, not a requirement") and not implemented here.

use crate::database::models::{DeviceCert, SyncFieldState};
#[cfg(test)]
use crate::database::models::SyncOutboxRow;
use crate::database::repositories::device_cert::DeviceCertRepository;
use crate::database::repositories::identity::IdentityRepository;
use crate::database::repositories::sync_field_state::SyncFieldStateRepository;
use crate::database::repositories::sync_outbox::SyncOutboxRepository;
use crate::database::repositories::sync_watermark::SyncWatermarkRepository;
use crate::sync::relay_client::SyncBlob;
use chrono::{DateTime, Utc};
use sqlx::{Error as SqlxError, SqlitePool};

/// Loads the local device cert and confirms it isn't expired, shared by
/// `outbox_worker` and `ws_client` (both only run once sync has a valid
/// cert -- design doc §6/§9's hard invariant). Returns `None` (never an
/// error) for "sync unavailable right now," a routine/expected state, not a
/// failure worth escalating.
pub async fn valid_local_cert(pool: &SqlitePool) -> Option<DeviceCert> {
    let cert = match DeviceCertRepository::get(pool).await {
        Ok(cert) => cert?,
        Err(e) => {
            log::warn!("sync: failed to load local device cert: {}", e);
            return None;
        }
    };

    let expired = DateTime::parse_from_rfc3339(&cert.expires_at)
        .map(|expires_at| expires_at.with_timezone(&Utc) <= Utc::now())
        .unwrap_or(true);

    if expired {
        return None;
    }

    Some(cert)
}

/// The two fields synced in this milestone. See the module doc comment above
/// for why `notes` maps to `summary_processes.result`, not the unused
/// `meeting_notes` table.
pub const FIELD_TITLE: &str = "title";
pub const FIELD_NOTES: &str = "notes";

/// Resolves "this device's id" for local sync bookkeeping: the
/// server-assigned `device_cert.device_id` once sync has been enabled
/// (design doc §5 -- this is the id that will appear in every blob this
/// device pushes, since vaerksted-sync derives it from the cert, not from
/// anything the client sends), falling back to M1's local
/// `device_identity.device_id` before that (generating one if even that
/// doesn't exist yet, so a local edit made before `get_device_identity` or
/// `enable_sync` has ever run still gets a stable id rather than a
/// throwaway one).
///
/// This id is used two ways: (1) tagging this device's own writes in
/// `sync_field_state` so `should_apply_incoming` can compare against them,
/// and (2) filtering self-echoes out of incoming blobs (`apply_incoming_blob`
/// below). Both uses are entirely local to this device -- the id is never
/// sent over the wire (pushes don't carry a device_id; vaerksted-sync
/// derives it from the authenticating cert), so the pre-cert fallback id
/// never needs to match what the server later assigns.
pub async fn local_device_id(pool: &SqlitePool) -> Result<String, SqlxError> {
    if let Some(cert) = DeviceCertRepository::get(pool).await? {
        return Ok(cert.device_id);
    }
    if let Some(identity) = IdentityRepository::get(pool).await? {
        return Ok(identity.device_id);
    }

    // No device_identity row yet either -- mirrors
    // `identity::commands::get_device_identity`'s creation path so a local
    // edit that happens to run before that command ever does still gets a
    // real, persisted device id.
    let signing_key = crate::identity::keypair::load_or_generate_signing_key().map_err(|e| {
        SqlxError::Protocol(format!(
            "failed to load or generate device identity key: {}",
            e
        ))
    })?;
    let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let device_id = format!("device-{}", uuid::Uuid::new_v4());
    let platform = crate::identity::current_platform();
    let created_at = Utc::now();

    IdentityRepository::create(pool, &device_id, &public_key_hex, platform, created_at).await?;
    Ok(device_id)
}

/// Records a local field edit: advances this device's logical clock, queues
/// an outbox row, and makes the local write win `sync_field_state`
/// immediately (design doc: "the local write always wins locally the
/// instant it happens -- no need to wait for a round trip").
///
/// **Called after a successful local write, never as part of that write's
/// own transaction** -- see the call sites in
/// `database::repositories::meeting::MeetingsRepository::update_meeting_title`/
/// `update_meeting_name` and
/// `database::repositories::summary::SummaryProcessesRepository::update_meeting_summary`.
/// Every failure here is logged and swallowed rather than propagated: per
/// the design doc's hard invariant, a sync-bookkeeping failure must never
/// surface as a failure of the local edit that already succeeded.
pub async fn record_local_edit(pool: &SqlitePool, meeting_id: &str, field: &str, payload: &str) {
    let device_id = match local_device_id(pool).await {
        Ok(id) => id,
        Err(e) => {
            log::warn!(
                "sync: failed to resolve local device id; local edit (meeting {}, field {}) will not be queued for sync: {}",
                meeting_id, field, e
            );
            return;
        }
    };

    let clock = match SyncWatermarkRepository::increment_local_logical_clock(pool).await {
        Ok(clock) => clock,
        Err(e) => {
            log::warn!(
                "sync: failed to advance local logical clock; local edit (meeting {}, field {}) will not be queued for sync: {}",
                meeting_id, field, e
            );
            return;
        }
    };

    if let Err(e) = SyncOutboxRepository::enqueue(pool, meeting_id, field, clock, payload).await {
        log::warn!(
            "sync: failed to enqueue outbox row for (meeting {}, field {}): {}",
            meeting_id, field, e
        );
    }

    if let Err(e) = SyncFieldStateRepository::set(pool, meeting_id, field, &device_id, clock).await {
        log::warn!(
            "sync: failed to update local field-state for (meeting {}, field {}): {}",
            meeting_id, field, e
        );
    }

    crate::sync::outbox_worker::nudge();
}

/// Pure last-write-wins comparison (design doc §9's LWW application rule):
/// apply an incoming write if there's no existing state for this field, the
/// incoming logical clock is strictly greater, or (on a tie) the incoming
/// device id sorts lexicographically after the existing one -- a
/// deterministic tiebreak so every device converges on the same winner.
/// Pure and synchronous on purpose: no network/DB access, fully unit
/// testable.
pub fn should_apply_incoming(
    existing: Option<&SyncFieldState>,
    incoming_device_id: &str,
    incoming_logical_clock: i64,
) -> bool {
    match existing {
        None => true,
        Some(state) => {
            incoming_logical_clock > state.logical_clock
                || (incoming_logical_clock == state.logical_clock && incoming_device_id > state.device_id.as_str())
        }
    }
}

/// Applies one incoming blob (from `GET /sync/pull` catch-up or a live WS
/// message) -- design doc §9's "LWW application" step, shared by both paths.
/// Returns `Ok(true)` if the blob was applied, `Ok(false)` if it was skipped
/// (self-echo or stale), so callers can log/count without re-deriving why.
pub async fn apply_incoming_blob(pool: &SqlitePool, blob: &SyncBlob) -> Result<bool, SqlxError> {
    let own_device_id = local_device_id(pool).await?;
    if blob.device_id == own_device_id {
        // The server already excludes the sender from WS fan-out, but
        // GET /sync/pull does not filter by sender -- an echo of our own
        // earlier push would otherwise be re-applied here even though
        // record_local_edit already applied it locally at write time.
        return Ok(false);
    }

    let existing = SyncFieldStateRepository::get(pool, &blob.meeting_id, &blob.field).await?;
    if !should_apply_incoming(existing.as_ref(), &blob.device_id, blob.logical_clock) {
        return Ok(false);
    }

    apply_field_to_local_db(pool, &blob.meeting_id, &blob.field, &blob.payload).await?;
    SyncFieldStateRepository::set(pool, &blob.meeting_id, &blob.field, &blob.device_id, blob.logical_clock).await?;
    Ok(true)
}

/// Writes an accepted incoming field value into the actual local table/
/// column it belongs to. Deliberately raw SQL rather than calling back into
/// `MeetingsRepository::update_meeting_title` / `SummaryProcessesRepository::
/// update_meeting_summary` -- those repository methods call
/// `record_local_edit` themselves (see the hooks added to them), and doing
/// so here would re-queue an incoming write as if it were a new local edit,
/// looping it straight back into the outbox.
async fn apply_field_to_local_db(
    pool: &SqlitePool,
    meeting_id: &str,
    field: &str,
    payload: &str,
) -> Result<(), SqlxError> {
    let now = Utc::now();
    match field {
        FIELD_TITLE => {
            sqlx::query("UPDATE meetings SET title = ?, updated_at = ? WHERE id = ?")
                .bind(payload)
                .bind(now)
                .bind(meeting_id)
                .execute(pool)
                .await?;
        }
        FIELD_NOTES => {
            // Mirrors SummaryProcessesRepository::update_meeting_summary's
            // upsert -- a meeting can receive a synced "notes" write before
            // any summary_processes row exists locally (e.g. it was
            // hand-edited on another device before this one ever ran AI
            // summarization).
            sqlx::query(
                r#"
                INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result)
                VALUES (?, 'completed', ?, ?, ?)
                ON CONFLICT(meeting_id) DO UPDATE SET
                    result = excluded.result,
                    updated_at = excluded.updated_at
                "#,
            )
            .bind(meeting_id)
            .bind(now)
            .bind(now)
            .bind(payload)
            .execute(pool)
            .await?;
        }
        other => {
            log::warn!("sync: ignoring incoming blob for unrecognized field '{}'", other);
        }
    }
    Ok(())
}

/// Test-only helper retained for `outbox_worker`'s tests, which need to
/// assert on outbox contents without duplicating `record_local_edit`'s
/// plumbing. Not used by production code.
#[cfg(test)]
pub async fn undelivered_outbox_rows(pool: &SqlitePool) -> Vec<SyncOutboxRow> {
    SyncOutboxRepository::find_undelivered(pool, 100)
        .await
        .expect("find_undelivered")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    /// Seeds a `device_cert` row so `local_device_id` resolves without
    /// falling through to `identity::keypair::load_or_generate_signing_key`
    /// -- that fallback opens the **real** OS keychain (see
    /// `identity::keypair`'s own test module doc comment on why its tests use
    /// a mock `Entry` instead), which is unsafe to depend on in a parallel,
    /// possibly-sandboxed/headless test run: concurrent real-keychain access
    /// from many tests at once has been observed to hang indefinitely here
    /// rather than error, rather than merely being slow. Every test below
    /// that exercises `record_local_edit`/`apply_incoming_blob` (both call
    /// `local_device_id`) seeds a cert first so that path is never taken.
    async fn seed_own_device_cert(pool: &SqlitePool) -> String {
        let far_future = (Utc::now() + chrono::Duration::days(30)).to_rfc3339();
        crate::database::repositories::device_cert::DeviceCertRepository::upsert(
            pool,
            "dev-self",
            "identity-1",
            "pk",
            &far_future,
            "sig",
        )
        .await
        .unwrap();
        "dev-self".to_string()
    }

    fn state(device_id: &str, logical_clock: i64) -> SyncFieldState {
        SyncFieldState {
            meeting_id: "m1".to_string(),
            field: "title".to_string(),
            device_id: device_id.to_string(),
            logical_clock,
        }
    }

    #[test]
    fn applies_when_no_existing_state() {
        assert!(should_apply_incoming(None, "dev-a", 1));
    }

    #[test]
    fn applies_when_incoming_clock_is_strictly_greater() {
        let existing = state("dev-a", 3);
        assert!(should_apply_incoming(Some(&existing), "dev-b", 4));
    }

    #[test]
    fn rejects_when_incoming_clock_is_strictly_less() {
        let existing = state("dev-a", 5);
        assert!(!should_apply_incoming(Some(&existing), "dev-b", 4));
    }

    #[test]
    fn tie_breaks_by_lexicographically_greater_device_id() {
        let existing = state("dev-a", 5);
        assert!(should_apply_incoming(Some(&existing), "dev-b", 5));
        assert!(!should_apply_incoming(Some(&existing), "dev-0", 5));
    }

    #[test]
    fn tie_with_equal_device_id_does_not_apply() {
        // Same device, same clock -- can't happen for a genuinely different
        // write, but the comparison must still be strict (not >=) so a
        // literal replay is a no-op rather than churn.
        let existing = state("dev-a", 5);
        assert!(!should_apply_incoming(Some(&existing), "dev-a", 5));
    }

    #[tokio::test]
    async fn record_local_edit_advances_clock_enqueues_outbox_and_sets_field_state() {
        let pool = test_pool().await;
        seed_own_device_cert(&pool).await;
        record_local_edit(&pool, "m1", FIELD_TITLE, "New Title").await;

        let watermark = SyncWatermarkRepository::get(&pool).await.unwrap();
        assert_eq!(watermark.local_logical_clock, 1);

        let rows = undelivered_outbox_rows(&pool).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].meeting_id, "m1");
        assert_eq!(rows[0].field, FIELD_TITLE);
        assert_eq!(rows[0].payload, "New Title");
        assert_eq!(rows[0].logical_clock, 1);

        let field_state = SyncFieldStateRepository::get(&pool, "m1", FIELD_TITLE)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(field_state.logical_clock, 1);
    }

    #[tokio::test]
    async fn record_local_edit_increments_the_shared_clock_across_fields() {
        let pool = test_pool().await;
        seed_own_device_cert(&pool).await;
        record_local_edit(&pool, "m1", FIELD_TITLE, "T").await;
        record_local_edit(&pool, "m1", FIELD_NOTES, "N").await;

        let title_state = SyncFieldStateRepository::get(&pool, "m1", FIELD_TITLE)
            .await
            .unwrap()
            .unwrap();
        let notes_state = SyncFieldStateRepository::get(&pool, "m1", FIELD_NOTES)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(title_state.logical_clock, 1);
        assert_eq!(notes_state.logical_clock, 2);
    }

    async fn insert_meeting(pool: &SqlitePool, id: &str, title: &str) {
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, ?, ?, ?)",
        )
        .bind(id)
        .bind(title)
        .bind(Utc::now())
        .bind(Utc::now())
        .execute(pool)
        .await
        .unwrap();
    }

    fn blob(device_id: &str, field: &str, logical_clock: i64, payload: &str) -> SyncBlob {
        SyncBlob {
            id: "blob-1".to_string(),
            device_id: device_id.to_string(),
            identity_id: "identity-1".to_string(),
            meeting_id: "m1".to_string(),
            field: field.to_string(),
            logical_clock,
            payload: payload.to_string(),
            server_seq: 1,
            created_at: Utc::now().to_rfc3339(),
        }
    }

    #[tokio::test]
    async fn apply_incoming_blob_writes_title_and_updates_field_state() {
        let pool = test_pool().await;
        seed_own_device_cert(&pool).await;
        insert_meeting(&pool, "m1", "Old Title").await;

        let applied = apply_incoming_blob(&pool, &blob("remote-device", FIELD_TITLE, 1, "New Title"))
            .await
            .unwrap();
        assert!(applied);

        let title: String = sqlx::query_scalar("SELECT title FROM meetings WHERE id = ?")
            .bind("m1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(title, "New Title");
    }

    #[tokio::test]
    async fn apply_incoming_blob_writes_notes_into_summary_processes() {
        let pool = test_pool().await;
        seed_own_device_cert(&pool).await;
        insert_meeting(&pool, "m1", "Title").await;

        let applied = apply_incoming_blob(&pool, &blob("remote-device", FIELD_NOTES, 1, r#"{"markdown":"hi"}"#))
            .await
            .unwrap();
        assert!(applied);

        let result: String = sqlx::query_scalar("SELECT result FROM summary_processes WHERE meeting_id = ?")
            .bind("m1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(result, r#"{"markdown":"hi"}"#);
    }

    #[tokio::test]
    async fn apply_incoming_blob_skips_a_stale_write() {
        let pool = test_pool().await;
        seed_own_device_cert(&pool).await;
        insert_meeting(&pool, "m1", "Title").await;
        SyncFieldStateRepository::set(&pool, "m1", FIELD_TITLE, "dev-z", 5)
            .await
            .unwrap();

        let applied = apply_incoming_blob(&pool, &blob("dev-a", FIELD_TITLE, 2, "Stale Title"))
            .await
            .unwrap();
        assert!(!applied);

        let title: String = sqlx::query_scalar("SELECT title FROM meetings WHERE id = ?")
            .bind("m1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(title, "Title", "stale write must not overwrite the local title");
    }

    #[tokio::test]
    async fn apply_incoming_blob_skips_a_self_echo() {
        let pool = test_pool().await;
        let own_id = seed_own_device_cert(&pool).await;
        insert_meeting(&pool, "m1", "Title").await;

        let applied = apply_incoming_blob(&pool, &blob(&own_id, FIELD_TITLE, 1, "Echoed Title"))
            .await
            .unwrap();
        assert!(!applied);

        let title: String = sqlx::query_scalar("SELECT title FROM meetings WHERE id = ?")
            .bind("m1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(title, "Title", "an echo of our own write must not be re-applied");
    }
}
