//! The engine's local bookkeeping tables (migration `20261013000000_sync_engine.sql`): what the
//! server is known to hold, the base each push is stamped against, the inbox of pulled records, and
//! per-meeting state. Thin SQL, no rules. Everything takes a connection so the caller decides the
//! transaction.

use super::doc::{Base, BaseElem, BaseField};
use super::hlc::Hlc;
use super::{read_setting, write_setting};
use sqlx::{FromRow, SqliteConnection};
use std::collections::BTreeMap;

// ---- Settings (`app_settings`, prefix `sync_`) ------------------------------------------------

pub const CURSOR_KEY: &str = "sync_cursor";
pub const ACCOUNT_KEY: &str = "sync_account_id";
pub const SERVER_DEVICE_KEY: &str = "sync_server_device_id";
pub const KEY_ID_KEY: &str = "sync_key_id";
pub const HISTORY_KEY: &str = "sync_history_choice";
pub const CUTOFF_KEY: &str = "sync_history_cutoff";
pub const ENABLED_AT_KEY: &str = "sync_enabled_at";
pub const WIFI_ONLY_KEY: &str = "sync_wifi_only_backfill";
pub const LAST_SYNCED_KEY: &str = "sync_last_synced_at";
pub const LAST_ERROR_KEY: &str = "sync_last_error";
pub const PAUSED_KEY: &str = "sync_paused";
pub const HOURS_CAP_KEY: &str = "sync_hours_cap";
/// `"true"` only when the wider history choices (last 30 days, everything) may be used. Off by default: counsel
/// has not approved syncing what was recorded before the person turned sync on.
pub const HISTORY_OPTIONS_KEY: &str = "sync_history_options";
pub const LAST_SWEEP_KEY: &str = "sync_last_sweep";

pub async fn get(conn: &mut SqliteConnection, key: &str) -> Result<Option<String>, sqlx::Error> {
    Ok(read_setting(conn, key).await?.filter(|v| !v.is_empty()))
}

pub async fn set(conn: &mut SqliteConnection, key: &str, value: &str) -> Result<(), sqlx::Error> {
    write_setting(conn, key, value).await
}

pub async fn clear(conn: &mut SqliteConnection, key: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM app_settings WHERE key = ?").bind(key).execute(conn).await?;
    Ok(())
}

// ---- sync_remote ------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRow {
    pub hlc: Hlc,
    pub deleted: bool,
    pub seq: i64,
}

pub async fn remote_get(conn: &mut SqliteConnection, kind: &str, object_id: &str) -> Result<Option<RemoteRow>, sqlx::Error> {
    let row: Option<(String, i64, i64)> = sqlx::query_as("SELECT hlc, deleted, seq FROM sync_remote WHERE kind = ? AND object_id = ?")
        .bind(kind)
        .bind(object_id)
        .fetch_optional(conn)
        .await?;
    Ok(row.and_then(|(h, d, seq)| Some(RemoteRow { hlc: h.parse().ok()?, deleted: d != 0, seq })))
}

pub async fn remote_put(conn: &mut SqliteConnection, kind: &str, object_id: &str, hlc: &Hlc, deleted: bool, seq: i64) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO sync_remote (kind, object_id, hlc, deleted, seq) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(kind, object_id) DO UPDATE SET hlc = excluded.hlc, deleted = excluded.deleted,
            seq = MAX(sync_remote.seq, excluded.seq)",
    )
    .bind(kind)
    .bind(object_id)
    .bind(hlc.to_string())
    .bind(deleted as i64)
    .bind(seq)
    .execute(conn)
    .await?;
    Ok(())
}

/// Tombstones the server holds for the objects of one meeting, with their clocks: the evidence for
/// telling a meeting-wide delete (every object shares one clock) from a single removal.
pub async fn remote_tombstones_of_meeting(conn: &mut SqliteConnection, meeting_id: &str) -> Result<Vec<(String, Hlc)>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT object_id, hlc FROM sync_remote WHERE deleted = 1 AND (object_id = ?1 OR object_id LIKE ?1 || '/%')",
    )
    .bind(meeting_id)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().filter_map(|(o, h)| Some((o, h.parse().ok()?))).collect())
}

// ---- sync_base --------------------------------------------------------------------------------

#[derive(FromRow)]
struct BaseRow {
    key: String,
    hlc: Option<String>,
    hlc2: Option<String>,
    hash: String,
    anc: String,
}

pub async fn base_load(conn: &mut SqliteConnection, kind: &str, object_id: &str) -> Result<Base, sqlx::Error> {
    let rows: Vec<BaseRow> = sqlx::query_as("SELECT key, hlc, hlc2, hash, anc FROM sync_base WHERE kind = ? AND object_id = ?")
        .bind(kind)
        .bind(object_id)
        .fetch_all(conn)
        .await?;
    let mut base = Base::default();
    for r in rows {
        if let Some(name) = r.key.strip_prefix("f:") {
            if let Some(h) = r.hlc.as_deref().and_then(|h| h.parse().ok()) {
                let anc: Vec<Hlc> = serde_json::from_str::<Vec<String>>(&r.anc)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|s| s.parse().ok())
                    .collect();
                base.fields.insert(name.to_string(), BaseField { h, hash: r.hash, anc });
            }
        } else if let Some(name) = r.key.strip_prefix("e:") {
            base.elems.insert(
                name.to_string(),
                BaseElem {
                    a: r.hlc.as_deref().and_then(|h| h.parse().ok()),
                    r: r.hlc2.as_deref().and_then(|h| h.parse().ok()),
                    hash: r.hash,
                },
            );
        }
    }
    Ok(base)
}

/// Replaces the base of an object.
pub async fn base_store(conn: &mut SqliteConnection, kind: &str, object_id: &str, base: &Base) -> Result<(), sqlx::Error> {
    base_clear(conn, kind, object_id).await?;
    for (name, f) in &base.fields {
        let anc: Vec<String> = f.anc.iter().map(|h| h.to_string()).collect();
        sqlx::query("INSERT INTO sync_base (kind, object_id, key, hlc, hlc2, hash, anc) VALUES (?, ?, ?, ?, NULL, ?, ?)")
            .bind(kind)
            .bind(object_id)
            .bind(format!("f:{name}"))
            .bind(f.h.to_string())
            .bind(&f.hash)
            .bind(serde_json::to_string(&anc).unwrap_or_else(|_| "[]".into()))
            .execute(&mut *conn)
            .await?;
    }
    for (name, e) in &base.elems {
        sqlx::query("INSERT INTO sync_base (kind, object_id, key, hlc, hlc2, hash, anc) VALUES (?, ?, ?, ?, ?, ?, '[]')")
            .bind(kind)
            .bind(object_id)
            .bind(format!("e:{name}"))
            .bind(e.a.map(|h| h.to_string()))
            .bind(e.r.map(|h| h.to_string()))
            .bind(&e.hash)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

pub async fn base_clear(conn: &mut SqliteConnection, kind: &str, object_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sync_base WHERE kind = ? AND object_id = ?").bind(kind).bind(object_id).execute(conn).await?;
    Ok(())
}

// ---- sync_inbox -------------------------------------------------------------------------------

#[derive(Debug, Clone, FromRow)]
pub struct InboxRow {
    pub kind: String,
    pub object_id: String,
    pub hlc: String,
    pub deleted: i64,
    pub ciphertext: Option<Vec<u8>>,
    pub seq: i64,
    pub state: String,
    pub note: Option<String>,
}

pub async fn inbox_put(
    conn: &mut SqliteConnection,
    kind: &str,
    object_id: &str,
    hlc: &str,
    deleted: bool,
    ciphertext: Option<&[u8]>,
    seq: i64,
) -> Result<(), sqlx::Error> {
    // Only ever replaces a record with a newer one; a duplicate or older delivery changes nothing.
    sqlx::query(
        "INSERT INTO sync_inbox (kind, object_id, hlc, deleted, ciphertext, seq, state, note, received_at)
         VALUES (?, ?, ?, ?, ?, ?, 'new', NULL, ?)
         ON CONFLICT(kind, object_id) DO UPDATE SET hlc = excluded.hlc, deleted = excluded.deleted,
            ciphertext = excluded.ciphertext, seq = excluded.seq, state = 'new', note = NULL,
            received_at = excluded.received_at
         WHERE excluded.hlc > sync_inbox.hlc",
    )
    .bind(kind)
    .bind(object_id)
    .bind(hlc)
    .bind(deleted as i64)
    .bind(ciphertext)
    .bind(seq)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn inbox_all(conn: &mut SqliteConnection) -> Result<Vec<InboxRow>, sqlx::Error> {
    sqlx::query_as("SELECT kind, object_id, hlc, deleted, ciphertext, seq, state, note FROM sync_inbox ORDER BY seq, kind, object_id")
        .fetch_all(conn)
        .await
}

/// What is waiting, without the ciphertext: enough to group it by meeting and fetch it a meeting at a time.
pub async fn inbox_index(conn: &mut SqliteConnection) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT kind, object_id FROM sync_inbox ORDER BY seq, kind, object_id").fetch_all(conn).await
}

pub async fn inbox_row(conn: &mut SqliteConnection, kind: &str, object_id: &str) -> Result<Option<InboxRow>, sqlx::Error> {
    sqlx::query_as("SELECT kind, object_id, hlc, deleted, ciphertext, seq, state, note FROM sync_inbox WHERE kind = ? AND object_id = ?")
        .bind(kind)
        .bind(object_id)
        .fetch_optional(conn)
        .await
}

pub async fn inbox_remove(conn: &mut SqliteConnection, kind: &str, object_id: &str, hlc: &str) -> Result<(), sqlx::Error> {
    // Only the version that was applied: a newer one that arrived meanwhile stays.
    sqlx::query("DELETE FROM sync_inbox WHERE kind = ? AND object_id = ? AND hlc = ?")
        .bind(kind)
        .bind(object_id)
        .bind(hlc)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn inbox_park(conn: &mut SqliteConnection, kind: &str, object_id: &str, hlc: &str, state: &str, note: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE sync_inbox SET state = ?, note = ? WHERE kind = ? AND object_id = ? AND hlc = ?")
        .bind(state)
        .bind(note)
        .bind(kind)
        .bind(object_id)
        .bind(hlc)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn inbox_counts(conn: &mut SqliteConnection) -> Result<BTreeMap<String, i64>, sqlx::Error> {
    let rows: Vec<(String, i64)> = sqlx::query_as("SELECT state, COUNT(*) FROM sync_inbox GROUP BY state").fetch_all(conn).await?;
    Ok(rows.into_iter().collect())
}

// ---- Other versions of a note ------------------------------------------------------------------

pub async fn others_load(conn: &mut SqliteConnection, note_id: &str) -> Result<BTreeMap<Hlc, serde_json::Value>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT hlc, text FROM sync_other_versions WHERE note_id = ?")
        .bind(note_id)
        .fetch_all(conn)
        .await?;
    Ok(rows.into_iter().filter_map(|(h, t)| Some((h.parse().ok()?, serde_json::Value::String(t)))).collect())
}

pub async fn others_store(
    conn: &mut SqliteConnection,
    note_id: &str,
    meeting_id: &str,
    others: &BTreeMap<Hlc, serde_json::Value>,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sync_other_versions WHERE note_id = ?").bind(note_id).execute(&mut *conn).await?;
    for (h, v) in others {
        if let Some(text) = v.as_str() {
            sqlx::query("INSERT INTO sync_other_versions (note_id, meeting_id, hlc, text) VALUES (?, ?, ?, ?)")
                .bind(note_id)
                .bind(meeting_id)
                .bind(h.to_string())
                .bind(text)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

// ---- Per-meeting state ------------------------------------------------------------------------

pub const STATE_SYNCED: &str = "synced";
pub const STATE_HELD_BACK: &str = "held_back";
pub const STATE_EVICTED: &str = "evicted";
pub const STATE_DELETED_ELSEWHERE: &str = "deleted_elsewhere";

pub async fn meeting_state(conn: &mut SqliteConnection, meeting_id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT state FROM sync_meetings WHERE meeting_id = ?").bind(meeting_id).fetch_optional(conn).await
}

pub async fn set_meeting_state(conn: &mut SqliteConnection, meeting_id: &str, state: &str, duration_seconds: Option<f64>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO sync_meetings (meeting_id, state, duration_seconds, updated_at) VALUES (?1, ?2, COALESCE(?3, 0), ?4)
         ON CONFLICT(meeting_id) DO UPDATE SET state = excluded.state,
            duration_seconds = COALESCE(?3, sync_meetings.duration_seconds), updated_at = excluded.updated_at",
    )
    .bind(meeting_id)
    .bind(state)
    .bind(duration_seconds)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn meeting_duration(conn: &mut SqliteConnection, meeting_id: &str) -> Result<Option<f64>, sqlx::Error> {
    sqlx::query_scalar("SELECT duration_seconds FROM sync_meetings WHERE meeting_id = ?").bind(meeting_id).fetch_optional(conn).await
}

/// Seconds of meeting the synced copy represents on this device: the meetings counted as synced.
pub async fn synced_seconds(conn: &mut SqliteConnection) -> Result<f64, sqlx::Error> {
    let s: Option<f64> = sqlx::query_scalar("SELECT SUM(duration_seconds) FROM sync_meetings WHERE state = 'synced'").fetch_one(conn).await?;
    Ok(s.unwrap_or(0.0))
}

/// Forgets everything the engine knows about a meeting (it is gone here): bases, remote states, chunk
/// maps, other versions. Does not touch the journal.
pub async fn forget_meeting(conn: &mut SqliteConnection, meeting_id: &str, keep_remote: bool) -> Result<(), sqlx::Error> {
    for sql in [
        "DELETE FROM sync_base WHERE object_id = ?1 OR object_id LIKE ?1 || '/%'",
        "DELETE FROM sync_chunk_lines WHERE meeting_id = ?1",
        "DELETE FROM sync_other_versions WHERE meeting_id = ?1",
        "DELETE FROM sync_lines_gen WHERE meeting_id = ?1",
        "DELETE FROM sync_retired_lines WHERE meeting_id = ?1",
    ] {
        sqlx::query(sql).bind(meeting_id).execute(&mut *conn).await?;
    }
    if !keep_remote {
        sqlx::query("DELETE FROM sync_remote WHERE object_id = ?1 OR object_id LIKE ?1 || '/%'").bind(meeting_id).execute(&mut *conn).await?;
    }
    Ok(())
}

/// Replaces the line ids recorded for chunk `chunk` of a meeting with `ids`, in two statements however many
/// lines there are (a chunk is about 200).
pub async fn chunk_lines_replace(conn: &mut SqliteConnection, meeting_id: &str, chunk: usize, ids: &[String]) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sync_chunk_lines WHERE meeting_id = ? AND chunk = ?").bind(meeting_id).bind(chunk as i64).execute(&mut *conn).await?;
    if ids.is_empty() {
        return Ok(());
    }
    let json = serde_json::to_string(ids).unwrap_or_else(|_| "[]".into());
    sqlx::query("INSERT OR REPLACE INTO sync_chunk_lines (meeting_id, chunk, line_id) SELECT ?1, ?2, value FROM json_each(?3)")
        .bind(meeting_id)
        .bind(chunk as i64)
        .bind(json)
        .execute(conn)
        .await?;
    Ok(())
}
