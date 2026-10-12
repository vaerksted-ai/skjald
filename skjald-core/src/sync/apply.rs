//! Applying what was pulled: decrypt, decide, merge, write. One transaction per meeting, so a crash
//! leaves either all of a meeting's pulled records applied or none, and re-applying is a no-op.
//!
//! **Nothing is deleted here except by a stated rule**, and every rule is in one of the two pure
//! functions below ([`decide_meeting`], [`decide_child`]) so it can be read and tested on its own:
//!
//! - a delete beats an older edit, a newer edit restores (the whole meeting is journaled again);
//! - a meeting under a legal hold is never deleted by a remote tombstone (it is flagged and stops
//!   syncing);
//! - a meeting this device's retention removed stays removed (an evicted meeting is not brought back,
//!   and a remote delete of it only forgets the bookkeeping);
//! - a record that cannot be read yet (no key, a newer Skjald wrote it, damaged) is kept in the inbox
//!   untouched and tried again.

use super::crypto::{self, CryptoError, DataKey, KeyStore, ObjectContext};
use super::doc::{base_of, merge, stamp, Base, Doc, DocError, Local};
use super::error::SyncError;
use super::generation;
use super::hlc::Hlc;
use super::journal::{self, Op};
use super::objects::{self, Address, Sub, Written};
use super::store::{self, InboxRow};
use sqlx::{SqliteConnection, SqlitePool};
use std::path::PathBuf;

pub struct ApplyConfig<'a> {
    pub keys: &'a dyn KeyStore,
    pub account_id: &'a str,
    /// The recordings folders a deleted meeting's folder may be removed from.
    pub roots: &'a [PathBuf],
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    pub applied: usize,
    pub deleted: usize,
    pub restored: usize,
    pub kept_by_hold: usize,
    pub skipped_evicted: usize,
    pub parked: usize,
    pub needs_key: usize,
    pub future: usize,
    pub corrupt: usize,
    pub repushed: usize,
}

// ---- The rules --------------------------------------------------------------------------------

/// What this device knows about a meeting when a remote record about it arrives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MeetingFacts {
    pub exists: bool,
    /// `meetings.held_at` is set.
    pub held: bool,
    /// A retention sweep removed it here.
    pub evicted: bool,
    /// The person deleted it here, at this clock.
    pub local_delete: Option<Hlc>,
    /// The newest change the person made to the meeting or anything in it here.
    pub newest_local_edit: Option<Hlc>,
    /// The server was known to hold it live before this pull.
    pub known_live_remote: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetingAction {
    /// Bring in the remote version, creating the meeting if it is not here.
    Merge,
    /// Same, but first forget the local delete: the remote edit is newer.
    CreateOverLocalDelete,
    /// Remove the meeting here.
    Delete,
    /// Nothing to remove (not here); just remember the tombstone.
    ForgetOnly,
    /// A hold wins: keep the meeting, flag it, stop syncing it.
    KeepHeld,
    /// Deleted elsewhere while evicted here: forget the bookkeeping stub.
    PurgeEvictedStub,
    /// An edit elsewhere does not bring an evicted meeting back.
    SkipEvicted,
    /// A local edit is newer than the remote delete: keep the meeting and send all of it again.
    RestoreLocal,
    /// The remote edit is older than the delete done here: the delete wins.
    IgnoreOlderThanLocalDelete,
    /// The server has it, this device does not and did not delete it: it was removed here some other
    /// way (retention). Treated as evicted, never recreated.
    TreatAsEvicted,
}

pub fn decide_meeting(f: &MeetingFacts, remote: Hlc, remote_deleted: bool) -> MeetingAction {
    if remote_deleted {
        return if f.held && f.exists {
            MeetingAction::KeepHeld
        } else if f.evicted {
            MeetingAction::PurgeEvictedStub
        } else if !f.exists {
            MeetingAction::ForgetOnly
        } else if f.newest_local_edit.is_some_and(|e| e > remote) {
            MeetingAction::RestoreLocal
        } else {
            MeetingAction::Delete
        };
    }
    if f.evicted {
        return MeetingAction::SkipEvicted;
    }
    if let Some(d) = f.local_delete {
        return if remote > d { MeetingAction::CreateOverLocalDelete } else { MeetingAction::IgnoreOlderThanLocalDelete };
    }
    if !f.exists {
        return if f.known_live_remote { MeetingAction::TreatAsEvicted } else { MeetingAction::Merge };
    }
    MeetingAction::Merge
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildAction {
    Merge,
    /// A tombstone for part of the meeting: remove it here.
    ApplyDelete,
    /// A newer local edit, or a meeting that was restored after the delete, beats the tombstone: keep
    /// it and send it again.
    KeepAndRepush,
    /// Older than a delete done here.
    IgnoreOlderThanLocalDelete,
}

/// `cascade`: the tombstone shares its clock with other objects of the meeting (it was part of
/// deleting the meeting). `meeting_newer`: the meeting itself has a live version newer than the
/// tombstone (it was restored or edited after).
pub fn decide_child(remote: Hlc, remote_deleted: bool, local_delete: Option<Hlc>, local_edit: Option<Hlc>, cascade: bool, meeting_newer: bool) -> ChildAction {
    if remote_deleted {
        if local_edit.is_some_and(|e| e > remote) || (cascade && meeting_newer) {
            return ChildAction::KeepAndRepush;
        }
        return ChildAction::ApplyDelete;
    }
    match local_delete {
        Some(d) if remote <= d => ChildAction::IgnoreOlderThanLocalDelete,
        _ => ChildAction::Merge,
    }
}

/// Objects of one meeting tombstoned under one clock were removed together.
pub fn is_cascade(clock: &Hlc, tombstones: &[(String, Hlc)]) -> bool {
    let mut ids: Vec<&str> = tombstones.iter().filter(|(_, h)| h == clock).map(|(o, _)| o.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    ids.len() >= 2
}

// ---- Reading what was pulled ------------------------------------------------------------------

#[derive(Debug)]
struct Incoming {
    row: InboxRow,
    addr: Address,
    hlc: Hlc,
    deleted: bool,
    doc: Option<Doc>,
}

enum Readable {
    Ready(Incoming),
    Kept { state: &'static str, note: String },
}

fn open_row(row: &InboxRow, cfg: &ApplyConfig<'_>) -> Readable {
    let Some(addr) = Address::parse(&row.kind, &row.object_id) else {
        return Readable::Kept { state: "unknown", note: "a kind or id this Skjald does not know".into() };
    };
    let Ok(hlc) = row.hlc.parse::<Hlc>() else {
        return Readable::Kept { state: "corrupt", note: "a clock value that does not parse".into() };
    };
    let deleted = row.deleted != 0;
    if deleted {
        return Readable::Ready(Incoming { row: row.clone(), addr, hlc, deleted, doc: None });
    }
    let bytes = row.ciphertext.clone().unwrap_or_default();
    let key_id = match crypto::envelope_key_id(&bytes) {
        Ok(id) => id,
        Err(CryptoError::UnsupportedVersion(v)) => return Readable::Kept { state: "future", note: format!("record format {v}") },
        Err(e) => return Readable::Kept { state: "corrupt", note: e.to_string() },
    };
    let key: DataKey = match cfg.keys.get(cfg.account_id, key_id) {
        Ok(Some(k)) => k,
        Ok(None) => return Readable::Kept { state: "needs_key", note: format!("key {key_id}") },
        Err(e) => return Readable::Kept { state: "needs_key", note: e.to_string() },
    };
    let ctx = ObjectContext { account_id: cfg.account_id, kind: &row.kind, object_id: &row.object_id, hlc: &row.hlc };
    let plain = match crypto::open(&key, &ctx, &bytes) {
        Ok(p) => p,
        Err(e) => return Readable::Kept { state: "corrupt", note: e.to_string() },
    };
    match Doc::decode(&plain) {
        Ok(doc) => Readable::Ready(Incoming { row: row.clone(), addr, hlc, deleted, doc: Some(doc) }),
        Err(DocError::Future(v)) => Readable::Kept { state: "future", note: format!("payload version {v}") },
        Err(DocError::Malformed(m)) => Readable::Kept { state: "corrupt", note: m },
    }
}

// ---- Applying ---------------------------------------------------------------------------------

/// Applies everything in the inbox that can be applied. Safe to call any number of times.
///
/// The inbox can hold a whole account (a new device's first pull), so it is never loaded as a whole:
/// the keys are grouped by meeting and one meeting's records are fetched, opened and applied at a time
/// (one transaction each), giving way to the runtime in between.
pub async fn apply_inbox(pool: &SqlitePool, cfg: &ApplyConfig<'_>) -> Result<ApplyReport, SyncError> {
    let index = {
        let mut conn = pool.acquire().await?;
        store::inbox_index(&mut conn).await?
    };
    let mut report = ApplyReport::default();
    // Tags (`None`) first, then meetings in the order their first record arrived. What is not an address
    // this build knows is kept as it is.
    let mut unknown: Vec<(String, String)> = Vec::new();
    let mut order_of_meetings: Vec<Option<String>> = Vec::new();
    let mut by_meeting: std::collections::HashMap<Option<String>, Vec<(String, String)>> = std::collections::HashMap::new();
    for (kind, object_id) in index {
        match Address::parse(&kind, &object_id) {
            Some(addr) => {
                let key = addr.meeting_id.clone();
                if !by_meeting.contains_key(&key) {
                    order_of_meetings.push(key.clone());
                }
                by_meeting.entry(key).or_default().push((kind, object_id));
            }
            None => unknown.push((kind, object_id)),
        }
    }
    order_of_meetings.sort_by_key(|k| k.is_some());

    for (kind, object_id) in unknown {
        let mut conn = pool.acquire().await?;
        if let Some(row) = store::inbox_row(&mut conn, &kind, &object_id).await? {
            if let Readable::Kept { state, note } = open_row(&row, cfg) {
                store::inbox_park(&mut conn, &row.kind, &row.object_id, &row.hlc, state, &note).await?;
                count_kept(&mut report, state);
            }
        }
    }

    for key in order_of_meetings {
        let keys = by_meeting.remove(&key).unwrap_or_default();
        let mut ready: Vec<Incoming> = Vec::new();
        {
            let mut conn = pool.acquire().await?;
            for (kind, object_id) in keys {
                let Some(row) = store::inbox_row(&mut conn, &kind, &object_id).await? else { continue };
                match open_row(&row, cfg) {
                    Readable::Ready(i) => ready.push(i),
                    Readable::Kept { state, note } => {
                        store::inbox_park(&mut conn, &row.kind, &row.object_id, &row.hlc, state, &note).await?;
                        count_kept(&mut report, state);
                    }
                }
            }
        }
        if ready.is_empty() {
            continue;
        }
        ready.sort_by_key(|i| (order(&i.addr.sub), i.row.seq));
        let mut folders: Vec<String> = Vec::new();
        let mut tx = pool.begin().await?;
        let mut local = ApplyReport::default();
        match &key {
            None => {
                for item in ready {
                    apply_tag(&mut tx, item, &mut local).await?;
                }
            }
            Some(m) => {
                // What the merge writes marks the meeting for the reconcile pass; those marks are the merge's
                // own and are forgotten, the ones that were there before it are somebody else's change.
                let before = super::dirty::snapshot_of(&mut tx, m).await?;
                apply_group(&mut tx, m, ready, &mut local, &mut folders).await?;
                super::dirty::forget_marks_made_since(&mut tx, m, &before).await?;
            }
        }
        tx.commit().await?;
        for folder in folders {
            crate::sessions::actions::remove_meeting_folder(std::path::Path::new(&folder), cfg.roots);
        }
        report.applied += local.applied;
        report.deleted += local.deleted;
        report.restored += local.restored;
        report.kept_by_hold += local.kept_by_hold;
        report.skipped_evicted += local.skipped_evicted;
        report.parked += local.parked;
        report.repushed += local.repushed;
        tokio::task::yield_now().await;
    }
    Ok(report)
}

fn count_kept(report: &mut ApplyReport, state: &str) {
    match state {
        "needs_key" => report.needs_key += 1,
        "future" => report.future += 1,
        _ => report.corrupt += 1,
    }
}

/// Meeting first, lines before what refers to them, tombstones with their kind.
fn order(sub: &Sub) -> u8 {
    match sub {
        Sub::Tag => 0,
        Sub::Meeting => 1,
        Sub::Lines(_) => 2,
        Sub::Outcome => 3,
        Sub::Edits(_) => 4,
        _ => 5,
    }
}

async fn finish(conn: &mut SqliteConnection, i: &Incoming) -> Result<(), SyncError> {
    store::remote_put(conn, &i.row.kind, &i.row.object_id, &i.hlc, i.deleted, i.row.seq).await?;
    store::inbox_remove(conn, &i.row.kind, &i.row.object_id, &i.row.hlc).await?;
    Ok(())
}

async fn park(conn: &mut SqliteConnection, i: &Incoming, why: &str, report: &mut ApplyReport) -> Result<(), SyncError> {
    store::inbox_park(conn, &i.row.kind, &i.row.object_id, &i.row.hlc, "parked", why).await?;
    report.parked += 1;
    Ok(())
}

async fn apply_tag(conn: &mut SqliteConnection, i: Incoming, report: &mut ApplyReport) -> Result<(), SyncError> {
    if i.deleted {
        let known = store::remote_get(conn, &i.row.kind, &i.row.object_id).await?;
        // A tag deleted elsewhere is removed here (its meetings are untagged by the foreign key),
        // unless a newer local change to the tag says otherwise.
        let local_edit = journal::get_entry(conn, &i.row.kind, &i.row.object_id).await?.filter(|e| e.op == Op::Upsert && e.explicit).map(|e| e.hlc);
        if local_edit.is_some_and(|e| e > i.hlc) {
            journal::record_upsert(conn, journal::ObjectKind::Tag, &i.row.object_id).await?;
            report.repushed += 1;
        } else {
            objects::delete_local(conn, &i.addr).await?;
            store::base_clear(conn, &i.row.kind, &i.row.object_id).await?;
            report.deleted += 1;
        }
        let _ = known;
        return finish(conn, &i).await;
    }
    match merge_in(conn, &i, report).await? {
        MergeResult::Merged => {}
        MergeResult::Parked(why) => return park(conn, &i, &why, report).await,
    }
    finish(conn, &i).await
}

enum MergeResult {
    Merged,
    Parked(String),
}

/// Merges one remote document into the local object and writes the result.
async fn merge_in(conn: &mut SqliteConnection, i: &Incoming, report: &mut ApplyReport) -> Result<MergeResult, SyncError> {
    let remote = i.doc.as_ref().expect("a live record has a document");
    let (kind, id) = (i.row.kind.as_str(), i.row.object_id.as_str());
    let base = store::base_load(conn, kind, id).await?;
    let entry = journal::get_entry(conn, kind, id).await?;
    let known = !base.fields.is_empty() || !base.elems.is_empty() || entry.is_some();

    let mut entry = entry;
    // Local changes that no write path journaled are journaled now, so they take part as local edits.
    let local = objects::read_local(conn, &i.addr).await?;
    if let (Some(l), true) = (&local, known) {
        let dirty = journal_is_dirty(conn, kind, id).await?;
        if !dirty && super::doc::differs(l, &base) {
            journal::record_reconciled(conn, i.addr.kind, id).await?;
            entry = journal::get_entry(conn, kind, id).await?;
        }
    }

    // A local copy this device never synced has no clock: it is older than anything remote.
    let local_doc = match (&local, known) {
        (Some(l), true) => {
            let at = entry.as_ref().map(|e| e.hlc).unwrap_or(Hlc { wall_ms: 0, counter: 0, node: [0; 4] });
            stamp(l, &base, at)
        }
        _ => {
            let mut d = Doc::new();
            if let Some(l) = &local {
                d.others = l.others.clone();
            }
            d
        }
    };
    let merged = merge(&local_doc, remote, i.addr.others_field());
    match objects::write_local(conn, &i.addr, &merged).await? {
        Written::Parked(why) => return Ok(MergeResult::Parked(why)),
        Written::Done { unapplied } => {
            let mut new_base: Base = base_of(&merged);
            for name in unapplied {
                new_base.fields.remove(&name);
                if let Some(old) = base.fields.get(&name) {
                    new_base.fields.insert(name, old.clone());
                }
            }
            store::base_store(conn, kind, id, &new_base).await?;
        }
    }
    if let Sub::Meeting = i.addr.sub {
        if store::meeting_state(conn, id).await?.is_none() {
            store::set_meeting_state(conn, id, store::STATE_SYNCED, None).await?;
        }
    }
    if &merged != remote {
        // This device holds something the server does not (a newer field, another version of a note).
        journal::record_upsert(conn, i.addr.kind, id).await?;
        report.repushed += 1;
    } else if let Some(e) = entry {
        journal::mark_clean(conn, kind, id, &e.hlc).await?;
    }
    report.applied += 1;
    Ok(MergeResult::Merged)
}

async fn journal_is_dirty(conn: &mut SqliteConnection, kind: &str, id: &str) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, i64>("SELECT dirty FROM sync_journal WHERE kind = ? AND object_id = ?").bind(kind).bind(id).fetch_optional(conn).await?.unwrap_or(0) == 1)
}

async fn meeting_facts(conn: &mut SqliteConnection, meeting: &str) -> Result<MeetingFacts, SyncError> {
    let row: Option<(Option<String>,)> = sqlx::query_as("SELECT held_at FROM meetings WHERE id = ?").bind(meeting).fetch_optional(&mut *conn).await?;
    let entries = journal::entries_of_meeting(conn, meeting).await?;
    let local_delete = entries.iter().find(|e| e.kind == "meeting" && e.object_id == meeting && e.op == Op::Delete).map(|e| e.hlc);
    let newest_local_edit = entries.iter().filter(|e| e.op == Op::Upsert && e.explicit).map(|e| e.hlc).max();
    let state = store::meeting_state(conn, meeting).await?;
    let known = store::remote_get(conn, "meeting", meeting).await?;
    Ok(MeetingFacts {
        exists: row.is_some(),
        held: row.as_ref().is_some_and(|r| r.0.is_some()),
        evicted: state.as_deref() == Some(store::STATE_EVICTED),
        local_delete,
        newest_local_edit,
        known_live_remote: known.is_some_and(|k| !k.deleted),
    })
}

async fn apply_group(conn: &mut SqliteConnection, meeting: &str, items: Vec<Incoming>, report: &mut ApplyReport, folders: &mut Vec<String>) -> Result<(), SyncError> {
    let state = store::meeting_state(conn, meeting).await?;

    // A meeting kept by a hold after a remote delete no longer takes part in sync.
    if state.as_deref() == Some(store::STATE_DELETED_ELSEWHERE) {
        for i in &items {
            finish(conn, i).await?;
            report.kept_by_hold += 1;
        }
        return Ok(());
    }

    let mut facts = meeting_facts(conn, meeting).await?;
    let mut meeting_gone = !facts.exists;
    let mut tombs = store::remote_tombstones_of_meeting(conn, meeting).await?;
    tombs.extend(items.iter().filter(|i| i.deleted).filter_map(|i| Some((i.row.object_id.clone(), i.hlc))));

    // The meeting object decides what happens to the rest.
    let mut skip_children = false;
    let mut restored_remote = false;
    let mut restore_local = false;
    let mut rest: Vec<Incoming> = Vec::new();
    for i in items {
        if i.addr.sub != Sub::Meeting {
            rest.push(i);
            continue;
        }
        match decide_meeting(&facts, i.hlc, i.deleted) {
            MeetingAction::Merge | MeetingAction::CreateOverLocalDelete => {
                if decide_meeting(&facts, i.hlc, i.deleted) == MeetingAction::CreateOverLocalDelete {
                    // The remote edit is newer than the delete done here: the meeting comes back.
                    sqlx::query("DELETE FROM sync_journal WHERE object_id = ?1 OR object_id LIKE ?1 || '/%'").bind(meeting).execute(&mut *conn).await?;
                    store::base_clear(conn, "meeting", meeting).await?;
                    facts.local_delete = None;
                    facts.newest_local_edit = None;
                    restored_remote = true;
                    report.restored += 1;
                }
                match merge_in(conn, &i, report).await? {
                    MergeResult::Merged => {
                        meeting_gone = false;
                        finish(conn, &i).await?;
                    }
                    MergeResult::Parked(why) => {
                        park(conn, &i, &why, report).await?;
                        skip_children = true;
                    }
                }
            }
            MeetingAction::IgnoreOlderThanLocalDelete => {
                finish(conn, &i).await?;
                skip_children = true;
            }
            MeetingAction::SkipEvicted => {
                finish(conn, &i).await?;
                report.skipped_evicted += 1;
                skip_children = true;
            }
            MeetingAction::TreatAsEvicted => {
                store::set_meeting_state(conn, meeting, store::STATE_EVICTED, None).await?;
                finish(conn, &i).await?;
                report.skipped_evicted += 1;
                skip_children = true;
            }
            MeetingAction::PurgeEvictedStub => {
                sqlx::query("DELETE FROM sync_meetings WHERE meeting_id = ?").bind(meeting).execute(&mut *conn).await?;
                store::forget_meeting(conn, meeting, true).await?;
                finish(conn, &i).await?;
                report.deleted += 1;
                skip_children = true;
            }
            MeetingAction::ForgetOnly => {
                store::forget_meeting(conn, meeting, true).await?;
                finish(conn, &i).await?;
                skip_children = true;
            }
            MeetingAction::KeepHeld => {
                store::set_meeting_state(conn, meeting, store::STATE_DELETED_ELSEWHERE, None).await?;
                finish(conn, &i).await?;
                report.kept_by_hold += 1;
                skip_children = true;
            }
            MeetingAction::Delete => {
                if let Some(folder) = objects::purge_meeting(conn, meeting).await? {
                    folders.push(folder);
                }
                sqlx::query("DELETE FROM sync_meetings WHERE meeting_id = ?").bind(meeting).execute(&mut *conn).await?;
                sqlx::query("DELETE FROM sync_journal WHERE object_id = ?1 OR object_id LIKE ?1 || '/%'").bind(meeting).execute(&mut *conn).await?;
                finish(conn, &i).await?;
                meeting_gone = true;
                report.deleted += 1;
                skip_children = true;
            }
            MeetingAction::RestoreLocal => {
                // A newer edit here beats the delete: keep the meeting and send all of it again.
                journal::record_meeting_all(conn, meeting, false).await?;
                finish(conn, &i).await?;
                restore_local = true;
                report.restored += 1;
                report.repushed += 1;
            }
        }
    }
    let _ = (restored_remote, restore_local);

    // The rest of the meeting's records.
    let meeting_newer = {
        let local_meeting = journal::get_entry(conn, "meeting", meeting).await?.filter(|e| e.op == Op::Upsert && e.explicit).map(|e| e.hlc);
        let remote_meeting = store::remote_get(conn, "meeting", meeting).await?.filter(|r| !r.deleted).map(|r| r.hlc);
        local_meeting.max(remote_meeting)
    };
    // The transcript generation (sync::generation): a newer one switches this device once all of its
    // chunks are here; until then nothing of it is applied and the old lines stay.
    let mut switch: Option<generation::Switch> = None;
    let mut local_gen = generation::current(conn, meeting).await?;
    let mut waiting_for_gen = false;
    if !skip_children && !meeting_gone {
        let records = rest.iter().filter(|i| !i.deleted && matches!(i.addr.sub, Sub::Lines(_))).map(|i| generation::ChunkRecord { addr: &i.addr, doc: i.doc.as_ref() });
        if let Some(p) = generation::pending(local_gen, records) {
            if p.complete {
                switch = Some(generation::begin_switch(conn, meeting, p.gen).await?);
                local_gen = Some(p.gen);
            } else {
                waiting_for_gen = true;
            }
        }
    }
    for i in rest {
        if skip_children {
            // The meeting is gone, evicted or held: nothing under it is applied. A child tombstone of
            // a deleted meeting is just remembered.
            finish(conn, &i).await?;
            continue;
        }
        let entry = journal::get_entry(conn, &i.row.kind, &i.row.object_id).await?;
        let local_delete = entry.as_ref().filter(|e| e.op == Op::Delete).map(|e| e.hlc);
        let local_edit = entry.as_ref().filter(|e| e.op == Op::Upsert && e.explicit).map(|e| e.hlc);
        let cascade = i.deleted && is_cascade(&i.hlc, &tombs);
        let meeting_newer_than = meeting_newer.is_some_and(|m| m > i.hlc);
        if meeting_gone && !i.deleted {
            // Waiting for the meeting this belongs to. Stale ones (older than the meeting's delete)
            // are dropped; the rest are kept.
            let tomb = store::remote_get(conn, "meeting", meeting).await?.filter(|r| r.deleted).map(|r| r.hlc);
            if tomb.is_some_and(|t| t > i.hlc) {
                finish(conn, &i).await?;
            } else {
                park(conn, &i, "waiting for the meeting", report).await?;
            }
            continue;
        }
        // Chunks of another generation than the one this device is on.
        if let Sub::Lines(_) = i.addr.sub {
            if i.addr.gen != local_gen {
                if i.addr.gen > local_gen {
                    park(conn, &i, "waiting for the rest of the new transcript", report).await?;
                } else {
                    // An older generation (a device that has not caught up wrote it, or it is a tombstone of
                    // one): never applied. A live one is tombstoned again so it cannot come back.
                    if !i.deleted {
                        journal::record_delete(conn, journal::ObjectKind::Lines, &i.row.object_id).await?;
                    }
                    finish(conn, &i).await?;
                }
                continue;
            }
            if waiting_for_gen && i.deleted {
                // A newer transcript is on its way: the old lines stay until it is all here.
                finish(conn, &i).await?;
                continue;
            }
        }
        // A correction that names a line a re-transcription replaced.
        if let (Sub::Edits(line), Some(doc)) = (&i.addr.sub, &i.doc) {
            if generation::is_retired(conn, meeting, line).await? {
                generation::park_retired_edit(conn, meeting, line, doc).await?;
                journal::record_delete(conn, journal::ObjectKind::Edits, &i.row.object_id).await?;
                finish(conn, &i).await?;
                report.parked += 1;
                continue;
            }
        }
        match decide_child(i.hlc, i.deleted, local_delete, local_edit, cascade, meeting_newer_than) {
            ChildAction::Merge => match merge_in(conn, &i, report).await? {
                MergeResult::Merged => finish(conn, &i).await?,
                MergeResult::Parked(why) => park(conn, &i, &why, report).await?,
            },
            ChildAction::ApplyDelete => {
                objects::delete_local(conn, &i.addr).await?;
                store::base_clear(conn, &i.row.kind, &i.row.object_id).await?;
                report.deleted += 1;
                finish(conn, &i).await?;
            }
            ChildAction::KeepAndRepush => {
                // Only worth sending if it exists here.
                if objects::read_local(conn, &i.addr).await?.is_some() {
                    journal::record_upsert(conn, i.addr.kind, &i.row.object_id).await?;
                    report.repushed += 1;
                }
                finish(conn, &i).await?;
            }
            ChildAction::IgnoreOlderThanLocalDelete => finish(conn, &i).await?,
        }
    }
    if let Some(sw) = switch {
        generation::finish_switch(conn, meeting, sw, report).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(wall: u64) -> Hlc {
        Hlc { wall_ms: wall, counter: 0, node: [1, 0, 0, 0] }
    }

    fn facts() -> MeetingFacts {
        MeetingFacts { exists: true, ..Default::default() }
    }

    #[test]
    fn a_delete_beats_an_older_edit_and_a_newer_edit_restores() {
        let mut f = facts();
        f.newest_local_edit = Some(h(5));
        assert_eq!(decide_meeting(&f, h(10), true), MeetingAction::Delete);
        f.newest_local_edit = Some(h(20));
        assert_eq!(decide_meeting(&f, h(10), true), MeetingAction::RestoreLocal);
        f.newest_local_edit = None;
        assert_eq!(decide_meeting(&f, h(10), true), MeetingAction::Delete);
    }

    #[test]
    fn a_hold_is_never_defeated_by_a_remote_delete() {
        for evicted in [false, true] {
            for edit in [None, Some(h(1)), Some(h(99))] {
                let f = MeetingFacts { exists: true, held: true, evicted, newest_local_edit: edit, ..Default::default() };
                assert_eq!(decide_meeting(&f, h(10), true), MeetingAction::KeepHeld);
            }
        }
        // ...but ordinary edits still merge into a held meeting.
        let f = MeetingFacts { exists: true, held: true, ..Default::default() };
        assert_eq!(decide_meeting(&f, h(10), false), MeetingAction::Merge);
    }

    #[test]
    fn an_evicted_meeting_is_not_brought_back_and_a_delete_only_forgets_it() {
        let f = MeetingFacts { exists: false, evicted: true, known_live_remote: true, ..Default::default() };
        assert_eq!(decide_meeting(&f, h(10), false), MeetingAction::SkipEvicted);
        assert_eq!(decide_meeting(&f, h(10), true), MeetingAction::PurgeEvictedStub);
    }

    #[test]
    fn a_meeting_the_server_has_and_this_device_lost_without_deleting_stays_gone() {
        let f = MeetingFacts { exists: false, known_live_remote: true, ..Default::default() };
        assert_eq!(decide_meeting(&f, h(10), false), MeetingAction::TreatAsEvicted);
        // A meeting the server had never shown this device is new.
        let f = MeetingFacts { exists: false, ..Default::default() };
        assert_eq!(decide_meeting(&f, h(10), false), MeetingAction::Merge);
    }

    #[test]
    fn a_local_delete_beats_an_older_remote_edit_and_a_newer_one_restores() {
        let f = MeetingFacts { exists: false, local_delete: Some(h(10)), ..Default::default() };
        assert_eq!(decide_meeting(&f, h(5), false), MeetingAction::IgnoreOlderThanLocalDelete);
        assert_eq!(decide_meeting(&f, h(10), false), MeetingAction::IgnoreOlderThanLocalDelete);
        assert_eq!(decide_meeting(&f, h(11), false), MeetingAction::CreateOverLocalDelete);
        // A remote delete of something already deleted here is just remembered.
        assert_eq!(decide_meeting(&f, h(11), true), MeetingAction::ForgetOnly);
    }

    #[test]
    fn a_single_removal_applies_but_a_meeting_wide_delete_does_not_defeat_a_newer_meeting() {
        // An untick elsewhere (one object, its own clock): applies, even though the meeting was edited later.
        assert_eq!(decide_child(h(10), true, None, None, false, true), ChildAction::ApplyDelete);
        // The same tombstone as part of deleting the meeting, which was edited after: kept.
        assert_eq!(decide_child(h(10), true, None, None, true, true), ChildAction::KeepAndRepush);
        // A meeting-wide delete that nothing came after: applies.
        assert_eq!(decide_child(h(10), true, None, None, true, false), ChildAction::ApplyDelete);
        // A newer local edit always beats the tombstone.
        assert_eq!(decide_child(h(10), true, None, Some(h(11)), false, false), ChildAction::KeepAndRepush);
        assert_eq!(decide_child(h(10), true, None, Some(h(9)), false, false), ChildAction::ApplyDelete);
        // Removed here and edited elsewhere later: the edit restores; earlier: ignored.
        assert_eq!(decide_child(h(12), false, Some(h(10)), None, false, false), ChildAction::Merge);
        assert_eq!(decide_child(h(9), false, Some(h(10)), None, false, false), ChildAction::IgnoreOlderThanLocalDelete);
    }

    #[test]
    fn objects_deleted_under_one_clock_are_a_cascade() {
        let t = |o: &str, w| (o.to_string(), h(w));
        assert!(is_cascade(&h(10), &[t("m/outcome", 10), t("m/ticks", 10)]));
        assert!(!is_cascade(&h(10), &[t("m/outcome", 10), t("m/ticks", 11)]));
        // The same object twice is one object.
        assert!(!is_cascade(&h(10), &[t("m/outcome", 10), t("m/outcome", 10)]));
    }
}
