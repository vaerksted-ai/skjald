//! Background outbox-drain worker (vaerksted-auth-and-sync M4). Mirrors
//! `webhooks::delivery_worker`'s "reliable async delivery with retry" shape
//! (read directly per the implementation plan's recommendation), adapted to
//! this queue's different delivery-ordering requirement: webhook deliveries
//! are independent and retried individually with their own per-item
//! schedule, but outbox rows for the *same* meeting/field must reach
//! vaerksted-sync in logical-clock order (design doc: "POSTs undelivered ...
//! rows to /sync/push in order"), so a single failure pauses the whole drain
//! pass rather than skipping ahead -- retrying out of order would let a
//! newer edit's logical clock overtake an older one that hasn't landed yet.
//! Retry-with-backoff is therefore implemented as backoff *between drain
//! passes* (exponential, capped) rather than per-item scheduling.
//!
//! **Hard invariant (design doc §6/§9, carried into M4): this worker only
//! ever gates *sync*, never local editing.** A missing/expired device cert,
//! or any push failure, is logged and leaves the outbox queued for the next
//! pass -- nothing here can block or fail a local write, since local writes
//! (`sync::engine::record_local_edit`) already completed and returned before
//! this worker ever sees the row.

use crate::database::repositories::sync_outbox::SyncOutboxRepository;
use crate::identity::keypair;
use crate::sync::engine::valid_local_cert;
use crate::sync::relay_client::SyncRelayClient;
use once_cell::sync::Lazy;
use sqlx::SqlitePool;
use std::time::Duration;
use tokio::sync::Notify;

/// Normal (no-failure) interval between drain passes.
const BASE_INTERVAL_SECS: u64 = 10;
/// Ceiling for the backoff after repeated failures (network down, relay
/// unreachable, etc.) -- keeps retrying, just not aggressively.
const MAX_INTERVAL_SECS: u64 = 300;
/// How many outbox rows a single drain pass pushes before yielding back to
/// the sleep/notify loop -- bounds a single pass's duration on a very deep
/// backlog (e.g. a device that was offline for a long time) without needing
/// a separate paging mechanism.
const BATCH_LIMIT: i64 = 200;

/// Fired by `sync::engine::record_local_edit` right after it enqueues a new
/// outbox row, so a fresh edit gets pushed promptly instead of waiting out
/// the full periodic interval -- design doc: "periodically (and/or
/// triggered right after an outbox insert)". A notify with no waiting task
/// (worker not spawned, or app hasn't reached that point in startup yet) is
/// a harmless no-op; the next spawn's first pass drains anything queued in
/// the meantime.
static DRAIN_NOTIFY: Lazy<Notify> = Lazy::new(Notify::new);

pub fn nudge() {
    DRAIN_NOTIFY.notify_one();
}

/// Spawns the outbox-drain loop. Fire-and-forget, same lifecycle pattern as
/// `webhooks::commands::spawn_startup_resume` / `sync::renewal::spawn` --
/// runs for the lifetime of the app.
pub fn spawn(pool: SqlitePool) {
    tauri::async_runtime::spawn(async move {
        let mut interval_secs = BASE_INTERVAL_SECS;
        loop {
            let outcome = drain_once(&pool).await;
            interval_secs = match outcome {
                DrainOutcome::NothingToDo | DrainOutcome::DrainedAll => BASE_INTERVAL_SECS,
                DrainOutcome::NotReady => BASE_INTERVAL_SECS,
                DrainOutcome::Failed => (interval_secs * 2).min(MAX_INTERVAL_SECS),
            };

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(interval_secs)) => {}
                _ = DRAIN_NOTIFY.notified() => {}
            }
        }
    });
}

enum DrainOutcome {
    /// No cert yet, or cert expired -- sync unavailable, outbox left as-is.
    NotReady,
    /// Cert valid, but nothing queued.
    NothingToDo,
    /// Cert valid, drained everything available (up to `BATCH_LIMIT`).
    DrainedAll,
    /// Cert valid, but a push failed partway through -- remaining rows stay
    /// queued for the next pass.
    Failed,
}

async fn drain_once(pool: &SqlitePool) -> DrainOutcome {
    let cert = match valid_local_cert(pool).await {
        Some(cert) => cert,
        None => return DrainOutcome::NotReady,
    };

    let rows = match SyncOutboxRepository::find_undelivered(pool, BATCH_LIMIT).await {
        Ok(rows) => rows,
        Err(e) => {
            log::warn!("sync outbox: failed to load undelivered rows: {}", e);
            return DrainOutcome::Failed;
        }
    };

    if rows.is_empty() {
        return DrainOutcome::NothingToDo;
    }

    let signing_key = match keypair::load_or_generate_signing_key() {
        Ok(key) => key,
        Err(e) => {
            log::warn!("sync outbox: failed to load device identity key: {}", e);
            return DrainOutcome::Failed;
        }
    };

    let client = SyncRelayClient::new();
    let row_count = rows.len();

    for row in rows {
        match client
            .push(&cert, &signing_key, &row.meeting_id, &row.field, row.logical_clock, &row.payload)
            .await
        {
            Ok(_blob) => {
                if let Err(e) = SyncOutboxRepository::mark_pushed(pool, row.id).await {
                    log::warn!(
                        "sync outbox: pushed row {} but failed to mark it delivered locally: {}",
                        row.id, e
                    );
                    // Treat as a failure for backoff purposes -- the next
                    // pass will re-push this row (vaerksted-sync's push is
                    // expected to be safely re-postable for a row that
                    // failed to be marked locally; worst case is a harmless
                    // duplicate blob server-side, not data loss).
                    return DrainOutcome::Failed;
                }
            }
            Err(e) => {
                log::warn!(
                    "sync outbox: push failed for meeting {} field {} (logical_clock {}), will retry: {}",
                    row.meeting_id, row.field, row.logical_clock, e
                );
                return DrainOutcome::Failed;
            }
        }
    }

    log::info!("sync outbox: drained {} row(s)", row_count);
    DrainOutcome::DrainedAll
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::device_cert::DeviceCertRepository;
    use crate::database::repositories::sync_outbox::SyncOutboxRepository;
    use crate::test_support::test_pool;
    use chrono::{Duration as ChronoDuration, Utc};

    #[tokio::test]
    async fn drain_is_not_ready_without_a_device_cert() {
        let pool = test_pool().await;
        SyncOutboxRepository::enqueue(&pool, "m1", "title", 1, "payload")
            .await
            .unwrap();

        let outcome = drain_once(&pool).await;
        assert!(matches!(outcome, DrainOutcome::NotReady));

        // The row must still be queued -- nothing was dropped.
        let rows = SyncOutboxRepository::find_undelivered(&pool, 10).await.unwrap();
        assert_eq!(rows.len(), 1);
    }

    #[tokio::test]
    async fn drain_is_not_ready_with_an_expired_cert() {
        let pool = test_pool().await;
        let expired = (Utc::now() - ChronoDuration::hours(1)).to_rfc3339();
        DeviceCertRepository::upsert(&pool, "dev-1", "id-1", "pk", &expired, "sig")
            .await
            .unwrap();
        SyncOutboxRepository::enqueue(&pool, "m1", "title", 1, "payload")
            .await
            .unwrap();

        let outcome = drain_once(&pool).await;
        assert!(matches!(outcome, DrainOutcome::NotReady));
    }

    #[tokio::test]
    async fn drain_is_a_noop_with_a_valid_cert_and_nothing_queued() {
        let pool = test_pool().await;
        let far_future = (Utc::now() + ChronoDuration::days(1)).to_rfc3339();
        DeviceCertRepository::upsert(&pool, "dev-1", "id-1", "pk", &far_future, "sig")
            .await
            .unwrap();

        let outcome = drain_once(&pool).await;
        assert!(matches!(outcome, DrainOutcome::NothingToDo));
    }

    #[tokio::test]
    async fn nudge_does_not_panic_with_no_worker_spawned() {
        // Just proves calling nudge() before any spawn() is a harmless no-op.
        nudge();
    }
}
