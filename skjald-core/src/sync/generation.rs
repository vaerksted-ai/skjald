//! Re-transcription and sync: the transcript generation (docs/SYNC_DESIGN.md section 3.1).
//!
//! "Transcribe again" replaces every `transcripts` row with new line ids, and the number of lines can
//! change. Lines, corrections, quotes and speaker assignments that other devices hold refer to the old
//! ids. The rule, in one paragraph:
//!
//! **A re-transcription starts a new generation of the transcript.** The generation is the clock value
//! it was made at (so two devices that re-transcribe at once are ordered, and the later one wins). The
//! first generation keeps the object ids it always had (`<m>/lines/<n>`); a later one puts its clock in
//! the id (`<m>/lines/g<clock>/<n>`), and chunk 0 says how many chunks there are. So lines of different
//! generations are different objects and are **never merged into each other**. The device that
//! re-transcribes tombstones the old chunks and every old correction object, upserts the new chunks and
//! the corrections the carry-over kept (`whisper::carry_over`, PR #157: a correction follows its line
//! when the new line covers the same time and the engine wrote the same words, otherwise it is parked in
//! `transcript_edits_detached`), and remembers the old line ids as retired.
//!
//! A device that receives a newer generation **switches** once all its chunks have arrived, in one
//! transaction: it reads its own lines and corrections, drops its old lines, takes the new ones and
//! runs the same carry-over on its own corrections. Same function, same inputs, so a correction both
//! devices had ends up in the same place (or parked) on both; a correction only this device had (made
//! offline against the old lines) follows its line, or is parked here. A correction that another device
//! keeps sending against a retired line is parked too. Nothing is deleted without a copy and old lines
//! never come back: a chunk or correction of an older generation is ignored and tombstoned.
//!
//! **Detached corrections are local.** They are a device's record of what its own re-transcription (or
//! the switch) could not move; a second device that went through the same switch has the same rows
//! because it ran the same rule. Syncing them as objects would need a new object kind in the service
//! and a screen to resolve them (the "other versions" screen is not built); until then local is
//! enough, nothing is lost, and they are still erased with the meeting.

use super::apply::ApplyReport;
use super::doc::Doc;
use super::hlc::Hlc;
use super::journal::{self, ids, ObjectKind, LINES_PER_CHUNK};
use super::objects::Address;
use super::{is_enabled, store};
use crate::whisper::carry_over::{self, NewLine, Snapshot};
use sqlx::SqliteConnection;
use std::collections::HashSet;

/// The generation of a meeting's transcript on this device. `None` is the first.
pub async fn current(conn: &mut SqliteConnection, meeting: &str) -> Result<Option<Hlc>, sqlx::Error> {
    let g: Option<String> = sqlx::query_scalar("SELECT gen FROM sync_lines_gen WHERE meeting_id = ?").bind(meeting).fetch_optional(conn).await?;
    Ok(g.and_then(|g| g.parse().ok()))
}

pub async fn set(conn: &mut SqliteConnection, meeting: &str, gen: Option<&Hlc>) -> Result<(), sqlx::Error> {
    match gen {
        Some(g) => {
            sqlx::query("INSERT INTO sync_lines_gen (meeting_id, gen) VALUES (?1, ?2) ON CONFLICT(meeting_id) DO UPDATE SET gen = excluded.gen")
                .bind(meeting)
                .bind(g.to_string())
                .execute(conn)
                .await?;
        }
        None => {
            sqlx::query("DELETE FROM sync_lines_gen WHERE meeting_id = ?").bind(meeting).execute(conn).await?;
        }
    }
    Ok(())
}

/// How many chunk objects a transcript of `lines` lines has in generation `gen`. A later generation always
/// has chunk 0, even when it has no lines (that is how a device learns the transcript was emptied).
pub fn chunks_for(lines: i64, gen: Option<&Hlc>) -> usize {
    let n = (lines.max(0) as usize).div_ceil(LINES_PER_CHUNK);
    if gen.is_some() {
        n.max(1)
    } else {
        n
    }
}

/// The object ids of every chunk of the current generation for a transcript of `lines` lines.
pub async fn chunk_ids(conn: &mut SqliteConnection, meeting: &str, lines: i64) -> Result<Vec<String>, sqlx::Error> {
    let gen = current(conn, meeting).await?;
    Ok((0..chunks_for(lines, gen.as_ref())).map(|c| ids::lines_gen(meeting, gen.as_ref(), c)).collect())
}

/// Object id of chunk `chunk` in the current generation.
pub async fn lines_object_id(conn: &mut SqliteConnection, meeting: &str, chunk: usize) -> Result<String, sqlx::Error> {
    let gen = current(conn, meeting).await?;
    Ok(ids::lines_gen(meeting, gen.as_ref(), chunk))
}

async fn retire(conn: &mut SqliteConnection, meeting: &str, line_ids: &[String]) -> Result<(), sqlx::Error> {
    for id in line_ids {
        sqlx::query("INSERT OR IGNORE INTO sync_retired_lines (meeting_id, line_id) VALUES (?, ?)").bind(meeting).bind(id).execute(&mut *conn).await?;
    }
    Ok(())
}

pub async fn is_retired(conn: &mut SqliteConnection, meeting: &str, line_id: &str) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, i64>("SELECT 1 FROM sync_retired_lines WHERE meeting_id = ? AND line_id = ?").bind(meeting).bind(line_id).fetch_optional(conn).await?.is_some())
}

/// The re-transcribing device's half. Called inside the transaction that replaced the lines (the
/// carry-over has run, the corrections that followed are in `transcript_edits`). Does nothing at all
/// while sync is off.
pub async fn after_replace(conn: &mut SqliteConnection, meeting: &str, old_line_ids: &[String]) -> Result<(), sqlx::Error> {
    if !is_enabled(conn).await {
        return Ok(());
    }
    let new_gen = journal::next_hlc(conn).await?;
    retire(conn, meeting, old_line_ids).await?;

    // Tombstones: every chunk the service holds (any generation), and every correction object whose line
    // is gone. A correction that was carried has a new line id, so it is a different object.
    let live_chunks: Vec<String> = sqlx::query_scalar("SELECT object_id FROM sync_remote WHERE kind = 'lines' AND deleted = 0 AND object_id LIKE ?1 || '/lines/%'").bind(meeting).fetch_all(&mut *conn).await?;
    for id in live_chunks {
        journal::record_delete(conn, ObjectKind::Lines, &id).await?;
    }
    let current_edits: Vec<String> = sqlx::query_scalar("SELECT line_id FROM transcript_edits WHERE meeting_id = ?").bind(meeting).fetch_all(&mut *conn).await?;
    let keep: HashSet<&str> = current_edits.iter().map(String::as_str).collect();
    let live_edits: Vec<String> = sqlx::query_scalar("SELECT object_id FROM sync_remote WHERE kind = 'edits' AND deleted = 0 AND object_id LIKE ?1 || '/edits/%'").bind(meeting).fetch_all(&mut *conn).await?;
    for id in live_edits {
        let line = id.rsplit_once("/edits/").map(|(_, l)| l).unwrap_or_default();
        if !keep.contains(line) {
            journal::record_delete(conn, ObjectKind::Edits, &id).await?;
        }
    }

    // The new generation.
    set(conn, meeting, Some(&new_gen)).await?;
    sqlx::query("DELETE FROM sync_chunk_lines WHERE meeting_id = ?").bind(meeting).execute(&mut *conn).await?;
    sqlx::query("DELETE FROM sync_base WHERE kind = 'lines' AND object_id LIKE ?1 || '/lines/%'").bind(meeting).execute(&mut *conn).await?;

    // Upserts, for a meeting the service already knows. A meeting that is not (outside the history
    // window, held back) is picked up by the reconcile pass if and when it starts to sync: the triggers
    // marked it.
    let known = store::remote_get(conn, "meeting", meeting).await?.is_some_and(|r| !r.deleted);
    if known {
        let lines: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?").bind(meeting).fetch_one(&mut *conn).await?;
        for c in 0..chunks_for(lines, Some(&new_gen)) {
            journal::record_reconciled(conn, ObjectKind::Lines, &ids::lines_gen(meeting, Some(&new_gen), c)).await?;
        }
        for line in &current_edits {
            journal::record_reconciled(conn, ObjectKind::Edits, &ids::edits(meeting, line)).await?;
        }
        journal::record_reconciled(conn, ObjectKind::Meeting, &ids::meeting(meeting)).await?;
    }
    Ok(())
}

// ---- The receiving device's half ----------------------------------------------------------------

/// The newest generation among the live chunk records waiting for a meeting, and whether all its chunks
/// are there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pending {
    pub gen: Hlc,
    pub complete: bool,
}

pub struct ChunkRecord<'a> {
    pub addr: &'a Address,
    pub doc: Option<&'a Doc>,
}

/// Looks at the live `lines` records about to be applied. `None` when none of them is of a generation
/// newer than `local`.
pub fn pending<'a>(local: Option<Hlc>, records: impl Iterator<Item = ChunkRecord<'a>>) -> Option<Pending> {
    let records: Vec<ChunkRecord<'a>> = records.filter(|r| r.doc.is_some()).collect();
    let newest = records.iter().filter_map(|r| r.addr.gen).max()?;
    if local.is_some_and(|l| l >= newest) {
        return None;
    }
    let mut present: HashSet<usize> = HashSet::new();
    let mut total: Option<usize> = None;
    for r in &records {
        if r.addr.gen != Some(newest) {
            continue;
        }
        if let super::objects::Sub::Lines(n) = r.addr.sub {
            present.insert(n);
            if n == 0 {
                total = r.doc.and_then(|d| d.field("chunks")).and_then(|v| v.as_u64()).map(|t| t as usize);
            }
        }
    }
    let complete = match total {
        Some(t) => (0..t.max(1)).all(|i| present.contains(&i)),
        None => false,
    };
    Some(Pending { gen: newest, complete })
}

/// What the switch read before it dropped the old lines.
pub struct Switch {
    pub gen: Hlc,
    snapshot: Snapshot,
}

/// Drops this device's lines of the old generation and moves to `gen`. The device's own corrections and
/// quote links are kept in the returned value for [`finish_switch`].
pub async fn begin_switch(conn: &mut SqliteConnection, meeting: &str, gen: Hlc) -> Result<Switch, sqlx::Error> {
    let snapshot = carry_over::snapshot(conn, meeting).await?;
    let old: Vec<String> = snapshot.lines.iter().map(|l| l.id.clone()).collect();
    retire(conn, meeting, &old).await?;
    sqlx::query("DELETE FROM transcripts WHERE meeting_id = ?").bind(meeting).execute(&mut *conn).await?;
    sqlx::query("DELETE FROM sync_chunk_lines WHERE meeting_id = ?").bind(meeting).execute(&mut *conn).await?;
    sqlx::query("DELETE FROM sync_base WHERE kind IN ('lines', 'edits') AND object_id LIKE ?1 || '/%'").bind(meeting).execute(&mut *conn).await?;
    set(conn, meeting, Some(&gen)).await?;
    Ok(Switch { gen, snapshot })
}

/// After the new chunks (and the corrections that came with them) are written: runs the carry-over on
/// this device's own corrections. A correction that the new lines already have (it arrived from the
/// device that re-transcribed) is not overwritten; if this device's differs, this device's is parked.
/// Returns how many were parked.
pub async fn finish_switch(conn: &mut SqliteConnection, meeting: &str, switch: Switch, report: &mut ApplyReport) -> Result<(), sqlx::Error> {
    let rows: Vec<(String, String, Option<f64>, Option<f64>)> =
        sqlx::query_as("SELECT id, transcript, audio_start_time, audio_end_time FROM transcripts WHERE meeting_id = ?").bind(meeting).fetch_all(&mut *conn).await?;
    let new: Vec<NewLine> = rows.into_iter().filter_map(|(id, text, s, e)| Some(NewLine { id, text, start: s?, end: e? })).collect();
    let done = carry_over::restore_into(conn, meeting, &switch.snapshot, &new, true).await?;
    for line in &done.carried {
        // Not an edit made now: a delete made elsewhere still beats it (journal::record_reconciled).
        journal::record_reconciled(conn, ObjectKind::Edits, &ids::edits(meeting, line)).await?;
    }
    report.parked += done.detached;
    Ok(())
}

/// A correction that still names a retired line (another device made it against the old transcript, or
/// kept sending it): kept here, in the same place the carry-over parks them, and never applied.
pub async fn park_retired_edit(conn: &mut SqliteConnection, meeting: &str, line_id: &str, doc: &Doc) -> Result<(), sqlx::Error> {
    let text = doc.str_field("text").map(str::to_string);
    let speaker = match doc.str_field("speaker") {
        Some(name) if !name.trim().is_empty() => Some(super::objects::speaker_for_name_pub(conn, meeting, name).await?),
        _ => None,
    };
    if text.is_none() && speaker.is_none() {
        return Ok(());
    }
    let created = doc.str_field("created_at").map(str::to_string).unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
    sqlx::query(
        "INSERT OR IGNORE INTO transcript_edits_detached
            (meeting_id, old_line_id, original_text, line_start, line_end, line_speaker_id, text, speaker_id, edit_created_at, reason, detached_at)
         VALUES (?, ?, '', NULL, NULL, NULL, ?, ?, ?, 'line_replaced', ?)",
    )
    .bind(meeting)
    .bind(line_id)
    .bind(text)
    .bind(speaker)
    .bind(created)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(conn)
    .await?;
    Ok(())
}
