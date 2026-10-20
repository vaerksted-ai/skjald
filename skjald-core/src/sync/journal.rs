//! The change journal (docs/SYNC_DESIGN.md section 5).
//!
//! Every write path that touches a synced object calls [`record_upsert`] or [`record_delete`] with
//! the connection or transaction that made the change, so the journal row commits or rolls back
//! with the data. **While sync is disabled these do nothing** (one `SELECT` on `app_settings`, no
//! write), so existing behaviour is untouched.
//!
//! OPEN J1 (triggers or explicit calls) is answered "explicit calls" here, with the reasons in the
//! pull request: a trigger cannot tell a person's delete from a retention sweep's (both are
//! `DELETE FROM meetings`), and the design says a sweep must never tombstone; a trigger also exists
//! in every shipped database whether or not sync is on. The risk that a call site is forgotten is
//! covered by the source scan in `sync::tests::delete_sites_are_pinned`.
//!
//! The journal is coalesced: one row per `(kind, object_id)` holding the latest change. The engine
//! pushes the object's current state, so intermediate edits need no row of their own.

use super::hlc::{node_from_device_id, Hlc};
use super::{device_id, is_enabled, read_setting, write_setting, HLC_LAST_KEY};
use sqlx::{FromRow, SqliteConnection};

/// Roughly how many transcript lines make one `lines` object (design section 3).
pub const LINES_PER_CHUNK: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    Meeting,
    Outcome,
    Notes,
    Typed,
    Ticks,
    Lines,
    Edits,
    Tag,
    Quotes,
    Markers,
    Gaps,
}

impl ObjectKind {
    pub const ALL: [ObjectKind; 11] = [
        ObjectKind::Meeting,
        ObjectKind::Outcome,
        ObjectKind::Notes,
        ObjectKind::Typed,
        ObjectKind::Ticks,
        ObjectKind::Lines,
        ObjectKind::Edits,
        ObjectKind::Tag,
        ObjectKind::Quotes,
        ObjectKind::Markers,
        ObjectKind::Gaps,
    ];

    pub fn parse(kind: &str) -> Option<ObjectKind> {
        Self::ALL.into_iter().find(|k| k.as_str() == kind)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ObjectKind::Meeting => "meeting",
            ObjectKind::Outcome => "outcome",
            ObjectKind::Notes => "notes",
            ObjectKind::Typed => "typed",
            ObjectKind::Ticks => "ticks",
            ObjectKind::Lines => "lines",
            ObjectKind::Edits => "edits",
            ObjectKind::Tag => "tag",
            ObjectKind::Quotes => "quotes",
            ObjectKind::Markers => "markers",
            ObjectKind::Gaps => "gaps",
        }
    }
}

/// Object ids as the design's table in section 3 names them.
pub mod ids {
    pub fn meeting(meeting_id: &str) -> String {
        meeting_id.to_string()
    }
    pub fn outcome(meeting_id: &str) -> String {
        format!("{meeting_id}/outcome")
    }
    pub fn notes(meeting_id: &str) -> String {
        format!("{meeting_id}/notes")
    }
    pub fn typed(meeting_id: &str, note_id: &str) -> String {
        format!("{meeting_id}/typed/{note_id}")
    }
    pub fn ticks(meeting_id: &str) -> String {
        format!("{meeting_id}/ticks")
    }
    pub fn lines(meeting_id: &str, chunk: usize) -> String {
        format!("{meeting_id}/lines/{chunk}")
    }
    /// A chunk of a later transcript generation carries the clock it began at (sync::generation).
    pub fn lines_gen(meeting_id: &str, gen: Option<&super::super::hlc::Hlc>, chunk: usize) -> String {
        match gen {
            Some(g) => format!("{meeting_id}/lines/g{g}/{chunk}"),
            None => lines(meeting_id, chunk),
        }
    }
    pub fn edits(meeting_id: &str, line_id: &str) -> String {
        format!("{meeting_id}/edits/{line_id}")
    }
    pub fn quote(meeting_id: &str, quote_id: &str) -> String {
        format!("{meeting_id}/quote/{quote_id}")
    }
    pub fn markers(meeting_id: &str) -> String {
        format!("{meeting_id}/markers")
    }
    pub fn gaps(meeting_id: &str) -> String {
        format!("{meeting_id}/gaps")
    }
    /// A tag is addressed by its stable id (`tag-<hex>`, `tags.id`), so renaming it is an update.
    pub fn tag(tag_id: &str) -> String {
        tag_id.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Upsert,
    Delete,
}

impl Op {
    fn as_str(self) -> &'static str {
        match self {
            Op::Upsert => "upsert",
            Op::Delete => "delete",
        }
    }
}

/// One journal row, as the engine reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub kind: String,
    pub object_id: String,
    pub hlc: Hlc,
    pub op: Op,
    pub acked_hlc: Option<Hlc>,
    pub attempts: i64,
    /// A write path journaled this on purpose. Rows the reconcile pass or the backfill made are not
    /// explicit: they are the safety net, and they never beat a delete (see sync::apply).
    pub explicit: bool,
}

#[derive(FromRow)]
struct Row {
    kind: String,
    object_id: String,
    hlc: String,
    op: String,
    acked_hlc: Option<String>,
    attempts: i64,
    backfill: i64,
}

/// The next clock value, persisted through `conn` (so inside the caller's transaction a crash or a
/// rollback cannot reuse or skip a value that was stamped on a row that survived).
pub async fn next_hlc(conn: &mut SqliteConnection) -> Result<Hlc, sqlx::Error> {
    let device = device_id(conn).await?;
    let node = node_from_device_id(&device).map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
    let last = read_setting(conn, HLC_LAST_KEY).await?.and_then(|v| v.parse::<Hlc>().ok());
    let next = Hlc::tick(last, chrono::Utc::now().timestamp_millis().max(0) as u64, node);
    write_setting(conn, HLC_LAST_KEY, &next.to_string()).await?;
    Ok(next)
}

async fn record(conn: &mut SqliteConnection, kind: ObjectKind, object_id: &str, op: Op) -> Result<Option<Hlc>, sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(None);
    }
    let hlc = next_hlc(conn).await?;
    record_at(conn, kind, object_id, op, hlc, 0).await?;
    Ok(Some(hlc))
}

/// Writes the journal row with a clock the caller already took. `backfill` marks rows the first-enable
/// backfill made; any later change by the person clears it.
async fn record_at(conn: &mut SqliteConnection, kind: ObjectKind, object_id: &str, op: Op, hlc: Hlc, origin: i64) -> Result<(), sqlx::Error> {
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO sync_journal (kind, object_id, hlc, op, dirty, acked_hlc, attempts, created_at, updated_at, backfill)
         VALUES (?, ?, ?, ?, 1, NULL, 0, ?, ?, ?)
         ON CONFLICT(kind, object_id) DO UPDATE SET
            hlc = excluded.hlc, op = excluded.op, dirty = 1, attempts = 0, updated_at = excluded.updated_at,
            backfill = excluded.backfill",
    )
    .bind(kind.as_str())
    .bind(object_id)
    .bind(hlc.to_string())
    .bind(op.as_str())
    .bind(&now)
    .bind(&now)
    .bind(origin)
    .execute(conn)
    .await?;
    Ok(())
}

/// Journals an upsert for the first-enable backfill (held back on a metered network when the person
/// chose Wi-Fi only). Does nothing if the object already has a dirty row of its own.
pub async fn record_backfill(conn: &mut SqliteConnection, kind: ObjectKind, object_id: &str) -> Result<(), sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(());
    }
    let dirty: Option<i64> = sqlx::query_scalar("SELECT dirty FROM sync_journal WHERE kind = ? AND object_id = ?")
        .bind(kind.as_str())
        .bind(object_id)
        .fetch_optional(&mut *conn)
        .await?;
    if dirty == Some(1) {
        return Ok(());
    }
    let hlc = next_hlc(conn).await?;
    record_at(conn, kind, object_id, Op::Upsert, hlc, 1).await
}

/// Journals a change the reconcile pass found that no write path journaled.
pub async fn record_reconciled(conn: &mut SqliteConnection, kind: ObjectKind, object_id: &str) -> Result<(), sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(());
    }
    let hlc = next_hlc(conn).await?;
    record_at(conn, kind, object_id, Op::Upsert, hlc, 2).await
}

/// Takes a remote clock into account (the receive rule), persisting the result, so every stamp this
/// device makes afterwards is greater than anything it has seen. Does nothing while sync is off.
pub async fn observe_hlc(conn: &mut SqliteConnection, remote: Hlc) -> Result<(), sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(());
    }
    let device = device_id(conn).await?;
    let node = node_from_device_id(&device).map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
    let last = read_setting(conn, HLC_LAST_KEY).await?.and_then(|v| v.parse::<Hlc>().ok());
    let next = Hlc::observe(last, remote, chrono::Utc::now().timestamp_millis().max(0) as u64, node);
    write_setting(conn, HLC_LAST_KEY, &next.clock.to_string()).await
}

/// Marks a journal row clean without a push: the local state was just merged with the server's and
/// equals it, so there is nothing to send. Only if the row has not changed since `as_of`.
pub async fn mark_clean(conn: &mut SqliteConnection, kind: &str, object_id: &str, as_of: &Hlc) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE sync_journal SET dirty = 0 WHERE kind = ? AND object_id = ? AND hlc <= ?")
        .bind(kind)
        .bind(object_id)
        .bind(as_of.to_string())
        .execute(conn)
        .await?;
    Ok(())
}

/// The row for one object, whether or not it is dirty.
pub async fn get_entry(conn: &mut SqliteConnection, kind: &str, object_id: &str) -> Result<Option<JournalEntry>, sqlx::Error> {
    let row: Option<Row> = sqlx::query_as("SELECT kind, object_id, hlc, op, acked_hlc, attempts, backfill FROM sync_journal WHERE kind = ? AND object_id = ?")
        .bind(kind)
        .bind(object_id)
        .fetch_optional(conn)
        .await?;
    row.map(row_to_entry).transpose()
}

/// Every row of one meeting (the meeting object and everything under it), dirty or not.
pub async fn entries_of_meeting(conn: &mut SqliteConnection, meeting_id: &str) -> Result<Vec<JournalEntry>, sqlx::Error> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT kind, object_id, hlc, op, acked_hlc, attempts, backfill FROM sync_journal
         WHERE object_id = ?1 OR object_id LIKE ?1 || '/%'",
    )
    .bind(meeting_id)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(row_to_entry).collect()
}

fn row_to_entry(r: Row) -> Result<JournalEntry, sqlx::Error> {
    Ok(JournalEntry {
        hlc: r.hlc.parse().map_err(|e: super::hlc::HlcError| sqlx::Error::Protocol(e.to_string()))?,
        op: if r.op == "delete" { Op::Delete } else { Op::Upsert },
        acked_hlc: r.acked_hlc.and_then(|v| v.parse().ok()),
        kind: r.kind,
        object_id: r.object_id,
        attempts: r.attempts,
        explicit: r.backfill == 0,
    })
}

/// This object was created or changed. `Ok(None)` and nothing written while sync is off.
pub async fn record_upsert(conn: &mut SqliteConnection, kind: ObjectKind, object_id: &str) -> Result<Option<Hlc>, sqlx::Error> {
    record(conn, kind, object_id, Op::Upsert).await
}

/// This object was removed by the person (a tombstone). Never call it for a retention sweep.
pub async fn record_delete(conn: &mut SqliteConnection, kind: ObjectKind, object_id: &str) -> Result<Option<Hlc>, sqlx::Error> {
    record(conn, kind, object_id, Op::Delete).await
}

/// Everything not yet acknowledged, oldest clock first.
pub async fn list_dirty(conn: &mut SqliteConnection, limit: i64) -> Result<Vec<JournalEntry>, sqlx::Error> {
    list_dirty_opts(conn, limit, false).await
}

/// [`list_dirty`], optionally leaving out what the first-enable backfill queued (Wi-Fi only).
pub async fn list_dirty_opts(conn: &mut SqliteConnection, limit: i64, skip_backfill: bool) -> Result<Vec<JournalEntry>, sqlx::Error> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT kind, object_id, hlc, op, acked_hlc, attempts, backfill FROM sync_journal
         WHERE dirty = 1 AND (?2 = 0 OR backfill != 1) ORDER BY hlc ASC, kind ASC, object_id ASC LIMIT ?1",
    )
    .bind(limit)
    .bind(skip_backfill as i64)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(row_to_entry).collect()
}

/// Dirty rows that are only backfill.
pub async fn count_dirty_backfill(conn: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM sync_journal WHERE dirty = 1 AND backfill = 1").fetch_one(conn).await
}

pub async fn count_dirty(conn: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM sync_journal WHERE dirty = 1").fetch_one(conn).await
}

/// The server accepted `hlc` for this object. The row stops being dirty only if `hlc` is still the
/// latest local change: an edit made while the push was in flight keeps it dirty. Returns whether
/// the row was cleared.
pub async fn mark_acknowledged(conn: &mut SqliteConnection, kind: &str, object_id: &str, hlc: &Hlc) -> Result<bool, sqlx::Error> {
    let hlc = hlc.to_string();
    let cleared = sqlx::query(
        "UPDATE sync_journal SET acked_hlc = ?1, dirty = CASE WHEN hlc = ?1 THEN 0 ELSE 1 END, updated_at = ?2
         WHERE kind = ?3 AND object_id = ?4 AND (acked_hlc IS NULL OR acked_hlc < ?1)",
    )
    .bind(&hlc)
    .bind(chrono::Utc::now().to_rfc3339())
    .bind(kind)
    .bind(object_id)
    .execute(&mut *conn)
    .await?;
    if cleared.rows_affected() == 0 {
        return Ok(false);
    }
    let dirty: Option<i64> = sqlx::query_scalar("SELECT dirty FROM sync_journal WHERE kind = ? AND object_id = ?")
        .bind(kind)
        .bind(object_id)
        .fetch_optional(conn)
        .await?;
    Ok(dirty == Some(0))
}

// ---- Compound records for the write paths -------------------------------------------------------

fn chunk_count(lines: i64) -> usize {
    (lines.max(0) as usize).div_ceil(LINES_PER_CHUNK)
}

async fn strings(conn: &mut SqliteConnection, sql: &str, meeting_id: &str) -> Vec<String> {
    sqlx::query_scalar::<_, String>(sql).bind(meeting_id).fetch_all(conn).await.unwrap_or_default()
}

async fn line_count(conn: &mut SqliteConnection, meeting_id: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_one(conn)
        .await
        .unwrap_or(0)
}

/// A person deleted this meeting: a tombstone for the meeting and for every object that hangs off
/// it. **Call before the rows are deleted** (the child ids are read from them). Nothing happens while
/// sync is off.
pub async fn record_meeting_deleted(conn: &mut SqliteConnection, meeting_id: &str) -> Result<(), sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(());
    }
    let lines = line_count(conn, meeting_id).await;
    let edits = strings(conn, "SELECT line_id FROM transcript_edits WHERE meeting_id = ?", meeting_id).await;
    let typed = strings(conn, "SELECT id FROM meeting_typed_notes WHERE meeting_id = ?", meeting_id).await;
    let quotes = strings(conn, "SELECT id FROM quotes WHERE meeting_id = ?", meeting_id).await;

    // One clock for the whole cascade. A single removal (an untick, a reverted correction) has a clock
    // of its own; objects of one meeting that are tombstoned under the same clock were removed
    // together, which is how a device that meanwhile edited the meeting tells "the meeting was
    // deleted" from "this one thing was removed" (sync::apply).
    let at = next_hlc(conn).await?;
    let del = |k, id: String| (k, id);
    let mut all = vec![
        del(ObjectKind::Meeting, ids::meeting(meeting_id)),
        del(ObjectKind::Outcome, ids::outcome(meeting_id)),
        del(ObjectKind::Notes, ids::notes(meeting_id)),
        del(ObjectKind::Ticks, ids::ticks(meeting_id)),
        del(ObjectKind::Markers, ids::markers(meeting_id)),
        del(ObjectKind::Gaps, ids::gaps(meeting_id)),
    ];
    // The chunks of the generation this device is on, and any the service holds (of an older one too).
    let mut chunk_ids: Vec<String> = super::generation::chunk_ids(conn, meeting_id, lines).await?;
    let held: Vec<String> = sqlx::query_scalar("SELECT object_id FROM sync_remote WHERE kind = 'lines' AND deleted = 0 AND object_id LIKE ?1 || '/lines/%'")
        .bind(meeting_id)
        .fetch_all(&mut *conn)
        .await
        .unwrap_or_default();
    for id in held {
        if !chunk_ids.contains(&id) {
            chunk_ids.push(id);
        }
    }
    for id in chunk_ids {
        all.push(del(ObjectKind::Lines, id));
    }
    for line in edits {
        all.push(del(ObjectKind::Edits, ids::edits(meeting_id, &line)));
    }
    for id in typed {
        all.push(del(ObjectKind::Typed, ids::typed(meeting_id, &id)));
    }
    for id in quotes {
        all.push(del(ObjectKind::Quotes, ids::quote(meeting_id, &id)));
    }
    for (kind, id) in all {
        record_at(conn, kind, &id, Op::Delete, at, 0).await?;
    }
    Ok(())
}

/// Every object a meeting has right now, journaled as changed (the first-enable backfill, and a
/// restore after a newer edit beat a delete). `fresh` makes them ordinary changes; otherwise they are
/// backfill rows. Dependency order does not matter: a receiver parks what arrives before its meeting.
pub async fn record_meeting_all(conn: &mut SqliteConnection, meeting_id: &str, backfill: bool) -> Result<(), sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(());
    }
    let mut items: Vec<(ObjectKind, String)> = vec![
        (ObjectKind::Meeting, ids::meeting(meeting_id)),
        (ObjectKind::Outcome, ids::outcome(meeting_id)),
        (ObjectKind::Ticks, ids::ticks(meeting_id)),
        (ObjectKind::Markers, ids::markers(meeting_id)),
        (ObjectKind::Gaps, ids::gaps(meeting_id)),
    ];
    let lines = line_count(conn, meeting_id).await;
    for id in super::generation::chunk_ids(conn, meeting_id, lines).await? {
        items.push((ObjectKind::Lines, id));
    }
    for line in strings(conn, "SELECT line_id FROM transcript_edits WHERE meeting_id = ?", meeting_id).await {
        items.push((ObjectKind::Edits, ids::edits(meeting_id, &line)));
    }
    for id in strings(conn, "SELECT id FROM meeting_typed_notes WHERE meeting_id = ?", meeting_id).await {
        items.push((ObjectKind::Typed, ids::typed(meeting_id, &id)));
    }
    for id in strings(conn, "SELECT id FROM quotes WHERE meeting_id = ?", meeting_id).await {
        items.push((ObjectKind::Quotes, ids::quote(meeting_id, &id)));
    }
    for (kind, id) in items {
        if backfill {
            record_backfill(conn, kind, &id).await?;
        } else {
            record_upsert(conn, kind, &id).await?;
        }
    }
    Ok(())
}

/// The sync object id of a tag, giving it its stable id first if it has none. `None` while sync is off
/// (a database that never syncs never gets tag ids) or if the tag does not exist.
pub async fn tag_object_id(conn: &mut SqliteConnection, name: &str) -> Result<Option<String>, sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(None);
    }
    ensure_tag_id(conn, name).await
}

/// Gives the tag called `name` (any case) its stable id if it has none, and returns it.
pub async fn ensure_tag_id(conn: &mut SqliteConnection, name: &str) -> Result<Option<String>, sqlx::Error> {
    let row: Option<(Option<String>,)> = sqlx::query_as("SELECT id FROM tags WHERE name = ?").bind(name.trim()).fetch_optional(&mut *conn).await?;
    match row {
        None => Ok(None),
        Some((Some(id),)) => Ok(Some(id)),
        Some((None,)) => {
            let id = format!("tag-{}", uuid::Uuid::new_v4().simple());
            sqlx::query("UPDATE tags SET id = ? WHERE name = ? AND id IS NULL").bind(&id).bind(name.trim()).execute(&mut *conn).await?;
            Ok(Some(id))
        }
    }
}

/// The text of a meeting was rewritten in place (erasure: lines removed or words replaced). Upserts
/// every content object that exists now, and tombstones `lines` chunks that no longer exist
/// (`old_lines` is the line count before the change). Over-recording is safe: the journal coalesces.
pub async fn record_session_text_rewritten(conn: &mut SqliteConnection, meeting_id: &str, old_lines: i64) -> Result<(), sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(());
    }
    let now_lines = line_count(conn, meeting_id).await;
    record_upsert(conn, ObjectKind::Outcome, &ids::outcome(meeting_id)).await?;
    record_upsert(conn, ObjectKind::Notes, &ids::notes(meeting_id)).await?;
    record_upsert(conn, ObjectKind::Ticks, &ids::ticks(meeting_id)).await?;
    let gen = super::generation::current(conn, meeting_id).await?;
    for chunk in 0..super::generation::chunks_for(now_lines, gen.as_ref()) {
        record_upsert(conn, ObjectKind::Lines, &ids::lines_gen(meeting_id, gen.as_ref(), chunk)).await?;
    }
    for chunk in super::generation::chunks_for(now_lines, gen.as_ref())..super::generation::chunks_for(old_lines, gen.as_ref()) {
        record_delete(conn, ObjectKind::Lines, &ids::lines_gen(meeting_id, gen.as_ref(), chunk)).await?;
    }
    for line in strings(conn, "SELECT line_id FROM transcript_edits WHERE meeting_id = ?", meeting_id).await {
        record_upsert(conn, ObjectKind::Edits, &ids::edits(meeting_id, &line)).await?;
    }
    for id in strings(conn, "SELECT id FROM meeting_typed_notes WHERE meeting_id = ?", meeting_id).await {
        record_upsert(conn, ObjectKind::Typed, &ids::typed(meeting_id, &id)).await?;
    }
    for id in strings(conn, "SELECT id FROM quotes WHERE meeting_id = ?", meeting_id).await {
        record_upsert(conn, ObjectKind::Quotes, &ids::quote(meeting_id, &id)).await?;
    }
    Ok(())
}

/// The tag changed (renamed or removed), so every meeting carrying `tag_name` changed with it.
/// Read before a delete, after a rename. Nothing happens while sync is off.
pub async fn record_meetings_with_tag(conn: &mut SqliteConnection, tag_name: &str) -> Result<(), sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(());
    }
    let meetings: Vec<String> = sqlx::query_scalar("SELECT id FROM meetings WHERE tag = ?")
        .bind(tag_name)
        .fetch_all(&mut *conn)
        .await?;
    for id in meetings {
        record_upsert(conn, ObjectKind::Meeting, &ids::meeting(&id)).await?;
    }
    Ok(())
}

/// A speaker was given a new name: every meeting whose lines or corrections show that speaker changed
/// (the name travels as text inside them). Nothing happens while sync is off.
pub async fn record_speaker_renamed(conn: &mut SqliteConnection, speaker_id: &str) -> Result<(), sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(());
    }
    let meetings: Vec<String> = sqlx::query_scalar(
        "SELECT meeting_id FROM transcripts WHERE speaker_id = ?1
         UNION SELECT meeting_id FROM transcript_edits WHERE speaker_id = ?1",
    )
    .bind(speaker_id)
    .fetch_all(&mut *conn)
    .await?;
    for m in meetings {
        let lines = line_count(conn, &m).await;
        for id in super::generation::chunk_ids(conn, &m, lines).await? {
            record_upsert(conn, ObjectKind::Lines, &id).await?;
        }
        for line in strings(conn, "SELECT line_id FROM transcript_edits WHERE meeting_id = ? AND speaker_id IS NOT NULL", &m).await {
            record_upsert(conn, ObjectKind::Edits, &ids::edits(&m, &line)).await?;
        }
    }
    Ok(())
}

/// The number of transcript lines a meeting has now (for [`record_session_text_rewritten`]'s
/// `old_lines`), read only when sync is on.
pub async fn lines_before(conn: &mut SqliteConnection, meeting_id: &str) -> i64 {
    if !is_enabled(conn).await {
        return 0;
    }
    line_count(conn, meeting_id).await
}

/// Tombstones for the corrections and saved quotes of lines about to be removed (erasure). Call
/// before the delete; the quote ids are read from the rows.
pub async fn record_line_removed(conn: &mut SqliteConnection, meeting_id: &str, line_id: &str) -> Result<(), sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(());
    }
    record_delete(conn, ObjectKind::Edits, &ids::edits(meeting_id, line_id)).await?;
    let quotes: Vec<String> = sqlx::query_scalar("SELECT id FROM quotes WHERE meeting_id = ? AND line_id = ?")
        .bind(meeting_id)
        .bind(line_id)
        .fetch_all(&mut *conn)
        .await?;
    for id in quotes {
        record_delete(conn, ObjectKind::Quotes, &ids::quote(meeting_id, &id)).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::enable_for_test;
    use super::*;
    use crate::test_support::test_pool;

    async fn all(pool: &sqlx::SqlitePool) -> Vec<(String, String, String, i64)> {
        sqlx::query_as("SELECT kind, object_id, op, dirty FROM sync_journal ORDER BY kind, object_id")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn disabled_writes_no_journal_no_device_id_and_no_clock() {
        let pool = test_pool().await;
        let settings_before: Vec<(String, String)> =
            sqlx::query_as("SELECT key, value FROM app_settings ORDER BY key").fetch_all(&pool).await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        assert_eq!(record_upsert(&mut conn, ObjectKind::Meeting, "m").await.unwrap(), None);
        assert_eq!(record_delete(&mut conn, ObjectKind::Tag, "tag-x").await.unwrap(), None);
        record_meeting_deleted(&mut conn, "m").await.unwrap();
        record_session_text_rewritten(&mut conn, "m", 5).await.unwrap();
        record_line_removed(&mut conn, "m", "l").await.unwrap();
        assert_eq!(lines_before(&mut conn, "m").await, 0);
        drop(conn);
        assert!(all(&pool).await.is_empty());
        let settings_after: Vec<(String, String)> =
            sqlx::query_as("SELECT key, value FROM app_settings ORDER BY key").fetch_all(&pool).await.unwrap();
        assert_eq!(settings_before, settings_after);
    }

    #[tokio::test]
    async fn enabled_records_one_dirty_row_per_object_and_coalesces() {
        let pool = test_pool().await;
        enable_for_test(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        let first = record_upsert(&mut conn, ObjectKind::Meeting, "m1").await.unwrap().unwrap();
        let second = record_upsert(&mut conn, ObjectKind::Meeting, "m1").await.unwrap().unwrap();
        assert!(second > first);
        record_delete(&mut conn, ObjectKind::Ticks, "m1/ticks").await.unwrap();
        drop(conn);
        assert_eq!(
            all(&pool).await,
            vec![
                ("meeting".into(), "m1".into(), "upsert".into(), 1),
                ("ticks".into(), "m1/ticks".into(), "delete".into(), 1),
            ]
        );
        let stored: String = sqlx::query_scalar("SELECT hlc FROM sync_journal WHERE kind = 'meeting'").fetch_one(&pool).await.unwrap();
        assert_eq!(stored, second.to_string());
    }

    #[tokio::test]
    async fn a_later_delete_replaces_an_earlier_upsert_and_back() {
        let pool = test_pool().await;
        enable_for_test(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        record_upsert(&mut conn, ObjectKind::Quotes, "m/quote/q").await.unwrap();
        record_delete(&mut conn, ObjectKind::Quotes, "m/quote/q").await.unwrap();
        assert_eq!(list_dirty(&mut conn, 10).await.unwrap()[0].op, Op::Delete);
        record_upsert(&mut conn, ObjectKind::Quotes, "m/quote/q").await.unwrap();
        let rows = list_dirty(&mut conn, 10).await.unwrap();
        assert_eq!((rows.len(), rows[0].op), (1, Op::Upsert));
    }

    #[tokio::test]
    async fn clock_values_persist_and_increase_across_calls_and_the_device_id_is_used_as_node() {
        let pool = test_pool().await;
        enable_for_test(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        let a = next_hlc(&mut conn).await.unwrap();
        let b = next_hlc(&mut conn).await.unwrap();
        assert!(b > a);
        let device = device_id(&mut conn).await.unwrap();
        assert_eq!(hex::encode(a.node), device[..8]);
        let stored = read_setting(&mut conn, HLC_LAST_KEY).await.unwrap().unwrap();
        assert_eq!(stored, b.to_string());
        // A wall clock far in the past after a restart cannot reuse a stamp.
        write_setting(&mut conn, HLC_LAST_KEY, &Hlc { wall_ms: 9_000_000_000_000, counter: 4, node: b.node }.to_string()).await.unwrap();
        let c = next_hlc(&mut conn).await.unwrap();
        assert_eq!((c.wall_ms, c.counter), (9_000_000_000_000, 5));
    }

    #[tokio::test]
    async fn list_dirty_is_oldest_first_and_respects_the_limit() {
        let pool = test_pool().await;
        enable_for_test(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        for id in ["c", "a", "b"] {
            record_upsert(&mut conn, ObjectKind::Tag, id).await.unwrap();
        }
        let rows = list_dirty(&mut conn, 2).await.unwrap();
        assert_eq!(rows.iter().map(|r| r.object_id.as_str()).collect::<Vec<_>>(), ["c", "a"]);
        assert!(rows[0].hlc < rows[1].hlc);
    }

    #[tokio::test]
    async fn acknowledging_clears_only_the_change_that_was_pushed() {
        let pool = test_pool().await;
        enable_for_test(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        let pushed = record_upsert(&mut conn, ObjectKind::Outcome, "m/outcome").await.unwrap().unwrap();
        // An edit lands while the push is in flight.
        let newer = record_upsert(&mut conn, ObjectKind::Outcome, "m/outcome").await.unwrap().unwrap();
        assert!(!mark_acknowledged(&mut conn, "outcome", "m/outcome", &pushed).await.unwrap());
        let rows = list_dirty(&mut conn, 10).await.unwrap();
        assert_eq!((rows.len(), rows[0].acked_hlc), (1, Some(pushed)));
        assert!(mark_acknowledged(&mut conn, "outcome", "m/outcome", &newer).await.unwrap());
        assert!(list_dirty(&mut conn, 10).await.unwrap().is_empty());
        // Acknowledging an older value again changes nothing; an unknown object is a no-op.
        assert!(!mark_acknowledged(&mut conn, "outcome", "m/outcome", &pushed).await.unwrap());
        assert!(!mark_acknowledged(&mut conn, "outcome", "nope", &newer).await.unwrap());
        // A new change after the acknowledgement is dirty again and keeps the acked clock.
        let again = record_upsert(&mut conn, ObjectKind::Outcome, "m/outcome").await.unwrap().unwrap();
        let rows = list_dirty(&mut conn, 10).await.unwrap();
        assert_eq!((rows[0].hlc, rows[0].acked_hlc), (again, Some(newer)));
    }

    #[tokio::test]
    async fn a_journal_row_rolls_back_with_the_transaction_that_made_it() {
        let pool = test_pool().await;
        enable_for_test(&pool).await;
        let mut tx = pool.begin().await.unwrap();
        record_upsert(&mut tx, ObjectKind::Meeting, "m").await.unwrap();
        tx.rollback().await.unwrap();
        assert!(all(&pool).await.is_empty());
        // ...and so does the clock, so a rolled-back stamp is simply reused.
        assert!(sqlx::query_scalar::<_, String>("SELECT value FROM app_settings WHERE key = ?")
            .bind(HLC_LAST_KEY)
            .fetch_optional(&pool)
            .await
            .unwrap()
            .is_none());
    }

    #[test]
    fn object_ids_follow_the_design_table() {
        assert_eq!(ids::outcome("meeting-1"), "meeting-1/outcome");
        assert_eq!(ids::typed("meeting-1", "n"), "meeting-1/typed/n");
        assert_eq!(ids::lines("meeting-1", 2), "meeting-1/lines/2");
        assert_eq!(ids::edits("meeting-1", "transcript-x"), "meeting-1/edits/transcript-x");
        assert_eq!(ids::quote("meeting-1", "quote-q"), "meeting-1/quote/quote-q");
        assert_eq!(ids::tag("tag-abc"), "tag-abc");
        assert_eq!(chunk_count(0), 0);
        assert_eq!(chunk_count(1), 1);
        assert_eq!(chunk_count(200), 1);
        assert_eq!(chunk_count(201), 2);
    }
}
