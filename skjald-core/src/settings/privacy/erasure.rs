//! "Someone asked to be removed": find every place a person appears on this
//! device, and take them out.
//!
//! Erasure removes data. It does not overlay it: the `transcript_edits`
//! correction overlay keeps the original beside the correction, so erasure never
//! uses it. It rewrites the base rows, the overlay rows, notes, outcomes, titles,
//! consent participants, stored webhook payloads, the files in the session's
//! folder, the person's voice print, and finally compacts the database file so
//! deleted text does not linger in free pages.
//!
//! Each session is changed in one transaction; files are rewritten after it
//! commits. The whole operation can be run again after an interruption and finds
//! nothing left. A session on legal hold is never touched, in any mode.

use super::files::{self, RemovedLine};
use super::matching::{self, Needle};
use crate::sync::journal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{Connection, Row, SqliteConnection, SqlitePool};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErasureMode {
    /// Keep the lines, attribute them to a neutral "Speaker N", scrub the name from text.
    Replace,
    /// Delete the person's lines for good, scrub the name from what is left, rewrite outcomes.
    RemoveLines,
    /// Delete every session the person appears in, recordings included.
    DeleteSessions,
}

impl ErasureMode {
    fn key(self) -> &'static str {
        match self {
            ErasureMode::Replace => "replace",
            ErasureMode::RemoveLines => "removeLines",
            ErasureMode::DeleteSessions => "deleteSessions",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        match s {
            "replace" => Some(ErasureMode::Replace),
            "removeLines" => Some(ErasureMode::RemoveLines),
            "deleteSessions" => Some(ErasureMode::DeleteSessions),
            _ => None,
        }
    }
}

const TOO_SHORT: &str = "Type at least two characters of the name";

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchMatch {
    pub meeting_id: String,
    pub title: String,
    /// RFC3339.
    pub started_at: String,
    /// Lines attributed to the person's voice(s).
    pub line_count: usize,
    /// Other occurrences of the name in text (notes, outcome, titles, other
    /// people's lines, consent, sent payloads). Their own lines are not counted twice.
    pub mention_count: usize,
    /// On legal hold: an erasure will skip it.
    pub held: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub query: String,
    pub matches: Vec<SearchMatch>,
    /// Lines across every match, held or not.
    pub total_lines: usize,
    /// Voices of that name with a stored voice print.
    pub voice_prints: usize,
    /// Occurrences outside any session (dictations, vocabulary).
    pub other_mentions: usize,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct MeetingRow {
    id: String,
    title: String,
    created_at: String,
    started_at: Option<String>,
    folder_path: Option<String>,
    held_at: Option<String>,
}

impl MeetingRow {
    fn start_rfc3339(&self) -> String {
        self.started_at
            .as_deref()
            .and_then(super::parse_ts)
            .or_else(|| super::parse_ts(&self.created_at))
            .map(|d| d.to_rfc3339())
            .unwrap_or_else(|| self.created_at.clone())
    }
    /// The last component of the session folder's path.
    fn folder_name(&self) -> Option<String> {
        self.folder_path
            .as_deref()
            .and_then(|f| Path::new(f).file_name())
            .map(|n| n.to_string_lossy().to_string())
    }
}

async fn load_meetings(conn: &mut SqliteConnection) -> Result<Vec<MeetingRow>, sqlx::Error> {
    sqlx::query_as::<_, MeetingRow>(
        "SELECT id, title, created_at, started_at, folder_path, held_at FROM meetings ORDER BY created_at DESC",
    )
    .fetch_all(conn)
    .await
}

/// Voices whose name contains the searched name. The fixed "Me" voice never counts.
async fn matching_speakers(conn: &mut SqliteConnection, needle: &Needle) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id, display_name FROM speakers WHERE id != 'speaker-me'")
            .fetch_all(conn)
            .await?;
    Ok(rows.into_iter().filter(|(_, name)| matching::contains(name, needle)).map(|(id, _)| id).collect())
}

async fn has_voice_print(conn: &mut SqliteConnection, speaker_id: &str) -> Result<bool, sqlx::Error> {
    let (n,): (i64,) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM speakers WHERE id = ?1 AND voiceprint IS NOT NULL)
              + (SELECT COUNT(*) FROM speaker_embeddings WHERE speaker_id = ?1)",
    )
    .bind(speaker_id)
    .fetch_one(conn)
    .await?;
    Ok(n > 0)
}

/// One transcript line, with its correction overlay beside it.
#[derive(Debug, Clone)]
struct Line {
    id: String,
    text: String,
    start: Option<f64>,
    base_speaker: Option<String>,
    edit_speaker: Option<String>,
}

impl Line {
    /// Who the line is attributed to as the session shows it.
    fn speaker(&self) -> Option<&str> {
        self.edit_speaker.as_deref().or(self.base_speaker.as_deref())
    }
    fn refers_to(&self, speakers: &HashSet<String>) -> bool {
        self.base_speaker.as_ref().is_some_and(|s| speakers.contains(s))
            || self.edit_speaker.as_ref().is_some_and(|s| speakers.contains(s))
    }
}

async fn load_lines(conn: &mut SqliteConnection, meeting_id: &str) -> Result<Vec<Line>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT t.id, t.transcript, t.audio_start_time, t.speaker_id, e.speaker_id
         FROM transcripts t
         LEFT JOIN transcript_edits e ON e.line_id = t.id AND e.meeting_id = t.meeting_id
         WHERE t.meeting_id = ?
         ORDER BY t.audio_start_time",
    )
    .bind(meeting_id)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|r| -> Result<Line, sqlx::Error> {
            Ok(Line {
                id: r.try_get(0)?,
                text: r.try_get(1)?,
                start: r.try_get(2)?,
                base_speaker: r.try_get(3)?,
                edit_speaker: r.try_get(4)?,
            })
        })
        .collect()
}

/// A column to scrub, and whether it holds JSON.
struct Col {
    name: &'static str,
    json: bool,
}

const fn text(name: &'static str) -> Col {
    Col { name, json: false }
}
const fn json(name: &'static str) -> Col {
    Col { name, json: true }
}

/// Scrubs `cols` of every row of `table` matching `where_sql` (bound to
/// `binds`), skipping rows whose `skip_col` value is in `skip`. With `dry_run`
/// nothing is written. Returns the occurrences found.
#[allow(clippy::too_many_arguments)]
async fn scrub_table(
    conn: &mut SqliteConnection,
    table: &str,
    cols: &[Col],
    where_sql: &str,
    binds: &[&str],
    skip: Option<(&str, &HashSet<String>)>,
    needle: &Needle,
    dry_run: bool,
) -> Result<usize, sqlx::Error> {
    let names: Vec<&str> = cols.iter().map(|c| c.name).collect();
    let skip_select = skip.map(|(col, _)| format!(", {col}")).unwrap_or_default();
    let select = format!("SELECT rowid, {}{} FROM {} WHERE {}", names.join(", "), skip_select, table, where_sql);
    let mut q = sqlx::query(&select);
    for b in binds {
        q = q.bind(*b);
    }
    let rows = q.fetch_all(&mut *conn).await?;

    let mut total = 0;
    for row in rows {
        if let Some((_, set)) = skip {
            let key: Option<String> = row.try_get(cols.len() + 1)?;
            if key.is_some_and(|k| set.contains(&k)) {
                continue;
            }
        }
        let rowid: i64 = row.try_get(0)?;
        for (i, col) in cols.iter().enumerate() {
            let Some(value) = row.try_get::<Option<String>, _>(i + 1)? else { continue };
            let (next, hits) = if col.json {
                matching::scrub_json_text(&value, needle)
            } else {
                matching::scrub(&value, needle)
            };
            if hits == 0 {
                continue;
            }
            total += hits;
            if !dry_run {
                sqlx::query(&format!("UPDATE {} SET {} = ? WHERE rowid = ?", table, col.name))
                    .bind(next)
                    .bind(rowid)
                    .execute(&mut *conn)
                    .await?;
            }
        }
    }
    Ok(total)
}

/// Webhook deliveries that carry this session's data: outcome sends (tied to
/// the meeting) and `transcription.completed` (which names it in the payload).
const DELIVERY_WHERE: &str = "meeting_id = ?1 OR instr(payload, '\"meeting_id\":\"' || ?1 || '\"') > 0";

async fn scrub_deliveries(
    conn: &mut SqliteConnection,
    meeting_id: &str,
    needle: &Needle,
    dry_run: bool,
) -> Result<usize, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "SELECT id, payload, response_body_snippet, last_error FROM webhook_deliveries WHERE {DELIVERY_WHERE}"
    ))
    .bind(meeting_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut total = 0;
    for row in rows {
        let id: String = row.try_get(0)?;
        let payload: String = row.try_get(1)?;
        let snippet: Option<String> = row.try_get(2)?;
        let error: Option<String> = row.try_get(3)?;
        let (payload_next, a) = matching::scrub_json_text(&payload, needle);
        let (snippet_next, b) = snippet.as_deref().map(|s| matching::scrub(s, needle)).unwrap_or((String::new(), 0));
        let (error_next, c) = error.as_deref().map(|s| matching::scrub(s, needle)).unwrap_or((String::new(), 0));
        if a + b + c == 0 {
            continue;
        }
        total += a + b + c;
        if dry_run {
            continue;
        }
        sqlx::query(
            "UPDATE webhook_deliveries SET
                payload = ?, payload_hash = ?,
                response_body_snippet = CASE WHEN ? THEN ? ELSE response_body_snippet END,
                last_error = CASE WHEN ? THEN ? ELSE last_error END
             WHERE id = ?",
        )
        .bind(&payload_next)
        .bind(hex::encode(Sha256::digest(payload_next.as_bytes())))
        .bind(b > 0)
        .bind(snippet_next)
        .bind(c > 0)
        .bind(error_next)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    }
    Ok(total)
}

/// Every text a session keeps, scrubbed of the name: title, transcript rows and
/// the calendar attendees' names, their legacy summary columns, corrections, the summary input, the outcome and
/// its backup, notes (typed during, and written on the desktop), consent
/// participants and stored webhook payloads. Returns the occurrences.
async fn scrub_sources(
    conn: &mut SqliteConnection,
    meeting_id: &str,
    needle: &Needle,
    dry_run: bool,
    skip_lines: &HashSet<String>,
) -> Result<usize, sqlx::Error> {
    let id = [meeting_id];
    let mut n = 0;
    n += scrub_table(conn, "meetings", &[text("title"), json("calendar_attendees")], "id = ?", &id, None, needle, dry_run)
        .await?;
    n += scrub_table(
        conn,
        "transcripts",
        &[text("transcript"), text("summary"), text("action_items"), text("key_points")],
        "meeting_id = ?",
        &id,
        Some(("id", skip_lines)),
        needle,
        dry_run,
    )
    .await?;
    n += scrub_table(
        conn,
        "transcript_edits",
        &[text("text")],
        "meeting_id = ?",
        &id,
        Some(("line_id", skip_lines)),
        needle,
        dry_run,
    )
    .await?;
    // A correction a re-transcription could not move is still a copy of what was said.
    n += scrub_table(
        conn,
        "transcript_edits_detached",
        &[text("original_text"), text("text")],
        "meeting_id = ?",
        &id,
        None,
        needle,
        dry_run,
    )
    .await?;
    // A quote is a copy of what was said, so it carries the name like the line it came from.
    n += scrub_table(
        conn,
        "quotes",
        &[text("text"), text("speaker_name")],
        "meeting_id = ?",
        &id,
        Some(("line_id", skip_lines)),
        needle,
        dry_run,
    )
    .await?;
    n += scrub_table(
        conn,
        "transcript_chunks",
        &[text("transcript_text"), text("meeting_name")],
        "meeting_id = ?",
        &id,
        None,
        needle,
        dry_run,
    )
    .await?;
    n += scrub_table(
        conn,
        "summary_processes",
        &[json("result"), json("result_backup"), text("error"), json("metadata")],
        "meeting_id = ?",
        &id,
        None,
        needle,
        dry_run,
    )
    .await?;
    n += scrub_table(
        conn,
        "meeting_notes",
        &[text("notes_markdown"), json("notes_json")],
        "meeting_id = ?",
        &id,
        None,
        needle,
        dry_run,
    )
    .await?;
    n += scrub_table(conn, "meeting_typed_notes", &[text("text")], "meeting_id = ?", &id, None, needle, dry_run).await?;
    n += scrub_table(conn, "meeting_consent", &[json("participants")], "meeting_id = ?", &id, None, needle, dry_run)
        .await?;
    n += scrub_deliveries(conn, meeting_id, needle, dry_run).await?;
    Ok(n)
}

/// Text that belongs to no session: dictations and the shared vocabulary.
/// A vocabulary term that is the name is removed; a "misheard" spelling that is
/// the name is cleared. Returns how many records it found.
async fn scrub_other_records(conn: &mut SqliteConnection, needle: &Needle, dry_run: bool) -> Result<usize, sqlx::Error> {
    let mut total = 0;
    total += scrub_table(conn, "dictations", &[text("text")], "1 = 1", &[], None, needle, dry_run).await?;

    let rows = sqlx::query("SELECT id, term, misheard FROM dictionary").fetch_all(&mut *conn).await?;
    for row in rows {
        let id: String = row.try_get(0)?;
        let term: String = row.try_get(1)?;
        let misheard: Option<String> = row.try_get(2)?;
        if matching::contains(&term, needle) {
            total += 1;
            if !dry_run {
                sqlx::query("DELETE FROM dictionary WHERE id = ?").bind(id).execute(&mut *conn).await?;
            }
        } else if misheard.as_deref().is_some_and(|m| matching::contains(m, needle)) {
            total += 1;
            if !dry_run {
                sqlx::query("UPDATE dictionary SET misheard = NULL WHERE id = ?")
                    .bind(id)
                    .execute(&mut *conn)
                    .await?;
            }
        }
    }
    Ok(total)
}

struct Scan {
    lines: usize,
    mentions: usize,
    /// The session has anything of the person's: a voice, a mention, the name in its folder.
    matched: bool,
}

async fn scan_meeting(
    conn: &mut SqliteConnection,
    m: &MeetingRow,
    needle: &Needle,
    speakers: &HashSet<String>,
) -> Result<Scan, sqlx::Error> {
    let lines = load_lines(conn, &m.id).await?;
    let attributed: HashSet<String> =
        lines.iter().filter(|l| l.speaker().is_some_and(|s| speakers.contains(s))).map(|l| l.id.clone()).collect();
    let references = lines.iter().any(|l| l.refers_to(speakers));
    let mentions = scrub_sources(conn, &m.id, needle, true, &attributed).await?;
    let in_folder_name = m.folder_name().is_some_and(|n| matching::contains(&n, needle));
    Ok(Scan {
        lines: attributed.len(),
        mentions,
        matched: references || mentions > 0 || in_folder_name,
    })
}

/// Finds every place the name appears on this device. Read-only.
pub async fn search(pool: &SqlitePool, query: &str) -> Result<SearchResult, String> {
    let needle = Needle::new(query).ok_or_else(|| TOO_SHORT.to_string())?;
    let db = |e: sqlx::Error| format!("The search failed: {}", e);
    let mut conn = pool.acquire().await.map_err(db)?;

    let speakers = matching_speakers(&mut conn, &needle).await.map_err(db)?;
    let speaker_set: HashSet<String> = speakers.iter().cloned().collect();
    let mut voice_prints = 0;
    for s in &speakers {
        if has_voice_print(&mut conn, s).await.map_err(db)? {
            voice_prints += 1;
        }
    }

    let mut matches = Vec::new();
    for m in load_meetings(&mut conn).await.map_err(db)? {
        let scan = scan_meeting(&mut conn, &m, &needle, &speaker_set).await.map_err(db)?;
        if !scan.matched {
            continue;
        }
        matches.push((
            super::parse_ts(&m.start_rfc3339()),
            SearchMatch {
                started_at: m.start_rfc3339(),
                held: m.held_at.is_some(),
                meeting_id: m.id,
                title: m.title,
                line_count: scan.lines,
                mention_count: scan.mentions,
            },
        ));
    }
    matches.sort_by(|a, b| b.0.cmp(&a.0));
    let matches: Vec<SearchMatch> = matches.into_iter().map(|(_, m)| m).collect();
    let other_mentions = scrub_other_records(&mut conn, &needle, true).await.map_err(db)?;
    Ok(SearchResult {
        query: query.trim().to_string(),
        total_lines: matches.iter().map(|m| m.line_count).sum(),
        matches,
        voice_prints,
        other_mentions,
    })
}

// ---------------------------------------------------------------------------
// Receipts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HeldSession {
    pub meeting_id: String,
    pub title: String,
}

/// What was done, and when. Holds no name and nothing that identifies who asked.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ErasureReceipt {
    pub id: String,
    /// RFC3339.
    pub applied_at: String,
    pub mode: ErasureMode,
    /// Sessions that were changed (or, for `deleteSessions`, deleted).
    pub sessions_acted: usize,
    /// Transcript lines deleted (`removeLines` only).
    pub lines_removed: usize,
    /// Occurrences of the name replaced in text.
    pub mentions_replaced: usize,
    /// Outcome rewrites started (`removeLines`).
    pub outcomes_queued: usize,
    /// Outcomes that could not be rewritten and were blanked instead, so the
    /// removed content is not left in them (`removeLines`).
    pub outcomes_blanked: usize,
    pub voice_prints_deleted: usize,
    /// Dictations scrubbed and vocabulary entries removed.
    pub other_records_scrubbed: usize,
    /// Matches left alone because they are on legal hold.
    pub skipped_held: Vec<HeldSession>,
    /// False while the request is unfinished; running it again finishes it.
    pub complete: bool,
}

async fn insert_receipt(
    conn: &mut SqliteConnection,
    id: &str,
    mode: ErasureMode,
    held: &[MeetingRow],
) -> Result<(), sqlx::Error> {
    let now = chrono::Utc::now().to_rfc3339();
    let held_ids: Vec<&str> = held.iter().map(|m| m.id.as_str()).collect();
    sqlx::query("INSERT INTO erasure_receipts (id, applied_at, mode, skipped_held) VALUES (?, ?, ?, ?)")
        .bind(id)
        .bind(&now)
        .bind(mode.key())
        .bind(serde_json::to_string(&held_ids).unwrap_or_else(|_| "[]".into()))
        .execute(&mut *conn)
        .await?;
    for m in held {
        sqlx::query(
            "INSERT OR IGNORE INTO meeting_erasures (meeting_id, receipt_id, applied_at, mode, held) VALUES (?, ?, ?, ?, 1)",
        )
        .bind(&m.id)
        .bind(id)
        .bind(&now)
        .bind(mode.key())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

async fn bump_receipt(
    conn: &mut SqliteConnection,
    id: &str,
    lines: usize,
    mentions: usize,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE erasure_receipts SET sessions_acted = sessions_acted + 1,
            lines_removed = lines_removed + ?, mentions_replaced = mentions_replaced + ? WHERE id = ?",
    )
    .bind(lines as i64)
    .bind(mentions as i64)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn set_outcome_results(pool: &SqlitePool, id: &str, queued: usize, blanked: usize) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE erasure_receipts SET outcomes_queued = ?, outcomes_blanked = ? WHERE id = ?")
        .bind(queued as i64)
        .bind(blanked as i64)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

fn receipt_from_row(row: &sqlx::sqlite::SqliteRow, titles: &dyn Fn(&str) -> String) -> Result<ErasureReceipt, sqlx::Error> {
    let held_ids: Vec<String> = serde_json::from_str(&row.try_get::<String, _>("skipped_held")?).unwrap_or_default();
    let count = |col: &str| -> Result<usize, sqlx::Error> { Ok(row.try_get::<i64, _>(col)?.max(0) as usize) };
    Ok(ErasureReceipt {
        id: row.try_get("id")?,
        applied_at: row.try_get("applied_at")?,
        mode: ErasureMode::parse(&row.try_get::<String, _>("mode")?).unwrap_or(ErasureMode::Replace),
        sessions_acted: count("sessions_acted")?,
        lines_removed: count("lines_removed")?,
        mentions_replaced: count("mentions_replaced")?,
        outcomes_queued: count("outcomes_queued")?,
        outcomes_blanked: count("outcomes_blanked")?,
        voice_prints_deleted: count("voice_prints_deleted")?,
        other_records_scrubbed: count("other_records_scrubbed")?,
        skipped_held: held_ids
            .into_iter()
            .map(|id| HeldSession { title: titles(&id), meeting_id: id })
            .collect(),
        complete: row.try_get::<i64, _>("complete")? != 0,
    })
}

/// Receipts, newest first. Held sessions' titles are looked up now (the receipt
/// stores only their ids), so a session deleted since reads "Session removed".
pub async fn list_receipts(pool: &SqlitePool) -> Result<Vec<ErasureReceipt>, sqlx::Error> {
    let rows = sqlx::query("SELECT * FROM erasure_receipts ORDER BY applied_at DESC, rowid DESC")
        .fetch_all(pool)
        .await?;
    let titles: std::collections::HashMap<String, String> = sqlx::query_as::<_, (String, String)>("SELECT id, title FROM meetings")
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect();
    let lookup = |id: &str| titles.get(id).cloned().unwrap_or_else(|| "Session removed".to_string());
    rows.iter().map(|r| receipt_from_row(r, &lookup)).collect()
}

pub async fn get_receipt(pool: &SqlitePool, id: &str) -> Result<Option<ErasureReceipt>, sqlx::Error> {
    Ok(list_receipts(pool).await?.into_iter().find(|r| r.id == id))
}

// ---------------------------------------------------------------------------
// Apply
// ---------------------------------------------------------------------------

/// Only one erasure runs at a time; a second waits for the first.
pub static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Shown on an outcome that had to be blanked.
const BLANKED_NOTE: &str =
    "The outcome was removed because lines were erased from this session. Write it again to make a new one.";

/// A fresh anonymous voice for one session ("Speaker 3"), numbered past the
/// voices already in it. One per person per session, so an erased person cannot
/// be followed from session to session by their placeholder.
async fn fresh_placeholder(conn: &mut SqliteConnection, meeting_id: &str) -> Result<String, sqlx::Error> {
    let used: Vec<(String,)> = sqlx::query_as(
        "SELECT display_name FROM speakers WHERE id IN (
            SELECT speaker_id FROM transcripts WHERE meeting_id = ?1
            UNION SELECT speaker_id FROM transcript_edits WHERE meeting_id = ?1)",
    )
    .bind(meeting_id)
    .fetch_all(&mut *conn)
    .await?;
    let used: HashSet<String> = used.into_iter().map(|(n,)| n).collect();
    let n = (1..).find(|n| !used.contains(&format!("Speaker {n}"))).unwrap_or(1);
    let id = format!("speaker-{}", uuid::Uuid::new_v4());
    let now = chrono::Utc::now();
    sqlx::query(
        "INSERT INTO speakers (id, display_name, voiceprint, embedding_model, created_at, updated_at)
         VALUES (?, ?, NULL, NULL, ?, ?)",
    )
    .bind(&id)
    .bind(format!("Speaker {n}"))
    .bind(now)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(id)
}

/// Moves every remaining line (base row or correction) of the erased voices
/// onto a placeholder.
async fn reassign_to_placeholders(
    conn: &mut SqliteConnection,
    meeting_id: &str,
    speakers: &HashSet<String>,
) -> Result<(), sqlx::Error> {
    let present: Vec<(String,)> = sqlx::query_as(
        "SELECT speaker_id FROM transcripts WHERE meeting_id = ?1 AND speaker_id IS NOT NULL
         UNION SELECT speaker_id FROM transcript_edits WHERE meeting_id = ?1 AND speaker_id IS NOT NULL
         UNION SELECT speaker_id FROM transcript_edits_detached WHERE meeting_id = ?1 AND speaker_id IS NOT NULL
         UNION SELECT line_speaker_id FROM transcript_edits_detached WHERE meeting_id = ?1 AND line_speaker_id IS NOT NULL",
    )
    .bind(meeting_id)
    .fetch_all(&mut *conn)
    .await?;
    for (speaker,) in present.into_iter().filter(|(s,)| speakers.contains(s)) {
        let placeholder = fresh_placeholder(conn, meeting_id).await?;
        for (table, column) in [
            ("transcripts", "speaker_id"),
            ("transcript_edits", "speaker_id"),
            ("transcript_edits_detached", "speaker_id"),
            ("transcript_edits_detached", "line_speaker_id"),
        ] {
            sqlx::query(&format!("UPDATE {table} SET {column} = ? WHERE meeting_id = ? AND {column} = ?"))
                .bind(&placeholder)
                .bind(meeting_id)
                .bind(&speaker)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

struct SessionChange {
    lines_removed: usize,
    mentions_replaced: usize,
    removed: Vec<RemovedLine>,
    /// An outcome existed and was blanked: a rewrite has to be queued.
    outcome_blanked: bool,
}

/// `replace` / `removeLines` for one session, in one transaction.
async fn apply_session(
    conn: &mut SqliteConnection,
    m: &MeetingRow,
    needle: &Needle,
    mode: ErasureMode,
    speakers: &HashSet<String>,
    receipt_id: &str,
) -> Result<SessionChange, sqlx::Error> {
    let mut tx = conn.begin().await?;
    let mut change = SessionChange { lines_removed: 0, mentions_replaced: 0, removed: vec![], outcome_blanked: false };
    // Dormant: both are no-ops unless sync is on.
    let lines_at_start = journal::lines_before(&mut tx, &m.id).await;

    if mode == ErasureMode::RemoveLines {
        let lines = load_lines(&mut tx, &m.id).await?;
        for line in lines.iter().filter(|l| l.speaker().is_some_and(|s| speakers.contains(s))) {
            // Tombstones for the correction and saved quotes this line carried (read before they go).
            journal::record_line_removed(&mut tx, &m.id, &line.id).await?;
            sqlx::query("DELETE FROM transcript_edits WHERE meeting_id = ? AND line_id = ?")
                .bind(&m.id)
                .bind(&line.id)
                .execute(&mut *tx)
                .await?;
            // A saved quote is a copy of the line: removing the line removes it too.
            sqlx::query("DELETE FROM quotes WHERE meeting_id = ? AND line_id = ?")
                .bind(&m.id)
                .bind(&line.id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM transcripts WHERE id = ?").bind(&line.id).execute(&mut *tx).await?;
            change.lines_removed += 1;
            change.removed.push(RemovedLine { text: line.text.clone(), start: line.start });
        }
        // Corrections a re-transcription parked are copies of lines too: those of an erased voice go.
        for speaker in speakers {
            sqlx::query(
                "DELETE FROM transcript_edits_detached WHERE meeting_id = ?1 AND (line_speaker_id = ?2 OR speaker_id = ?2)",
            )
            .bind(&m.id)
            .bind(speaker)
            .execute(&mut *tx)
            .await?;
        }
        if change.lines_removed > 0 {
            // The old outcome and the input it was written from still say what
            // was removed. Delete them now: a rewrite replaces them, and if none
            // can run, nothing stale is left behind.
            let blanked = sqlx::query(
                "UPDATE summary_processes SET result = NULL, result_backup = NULL, result_backup_timestamp = NULL,
                    status = 'failed', error = ? WHERE meeting_id = ?",
            )
            .bind(BLANKED_NOTE)
            .bind(&m.id)
            .execute(&mut *tx)
            .await?;
            change.outcome_blanked = blanked.rows_affected() > 0;
            sqlx::query("UPDATE transcript_chunks SET transcript_text = '' WHERE meeting_id = ?")
                .bind(&m.id)
                .execute(&mut *tx)
                .await?;
        }
    }

    reassign_to_placeholders(&mut tx, &m.id, speakers).await?;
    change.mentions_replaced = scrub_sources(&mut tx, &m.id, needle, false, &HashSet::new()).await?;
    // A to-do tick is keyed by a hash of its item's text. The item's text was just rewritten (or
    // the outcome blanked), so ticks that no longer match an action are dropped with it.
    crate::sessions::ticks::prune_stale(&mut tx, &m.id).await?;
    // The text of this session was rewritten: the synced copy has to be rewritten with it.
    if change.lines_removed > 0 || change.mentions_replaced > 0 || change.outcome_blanked {
        journal::record_session_text_rewritten(&mut tx, &m.id, lines_at_start).await?;
    }

    sqlx::query(
        "INSERT OR REPLACE INTO meeting_erasures (meeting_id, receipt_id, applied_at, mode, lines_removed, mentions_replaced, held)
         VALUES (?, ?, ?, ?, ?, ?, 0)",
    )
    .bind(&m.id)
    .bind(receipt_id)
    .bind(chrono::Utc::now().to_rfc3339())
    .bind(mode.key())
    .bind(change.lines_removed as i64)
    .bind(change.mentions_replaced as i64)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(change)
}

/// Deletes a session and everything hanging off it, in one transaction.
async fn delete_session(conn: &mut SqliteConnection, m: &MeetingRow) -> Result<(), sqlx::Error> {
    delete_session_rows(conn, &m.id).await
}

/// The rows of one session, by id. Shared with "Delete everything" (privacy::wipe).
pub async fn delete_session_rows(conn: &mut SqliteConnection, meeting_id: &str) -> Result<(), sqlx::Error> {
    let mut tx = conn.begin().await?;
    // A person's delete (also "Delete everything" and erasing a whole session): tombstones for the
    // meeting and what hangs off it, read before the rows go. A no-op unless sync is on.
    journal::record_meeting_deleted(&mut tx, meeting_id).await?;
    sqlx::query(&format!("DELETE FROM webhook_deliveries WHERE {DELIVERY_WHERE}"))
        .bind(meeting_id)
        .execute(&mut *tx)
        .await?;
    for table in [
        "outcome_ticks",
        "quotes",
        "transcript_edits",
        "transcript_edits_detached",
        "transcript_chunks",
        "summary_processes",
        "transcripts",
        "meeting_notes",
        "meeting_typed_notes",
        "meeting_markers",
        "meeting_gaps",
        "meeting_consent",
        "meeting_erasures",
    ] {
        sqlx::query(&format!("DELETE FROM {table} WHERE meeting_id = ?")).bind(meeting_id).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM meetings WHERE id = ?").bind(meeting_id).execute(&mut *tx).await?;
    tx.commit().await
}

/// Deletes the voice prints of the erased voices (the stored centroid and every
/// sample) and, when no session still uses one, the voice itself. A voice that
/// only a held session uses keeps its row, and so its name, for that session.
/// Returns how many voice prints there were.
async fn delete_voice_prints(conn: &mut SqliteConnection, speakers: &[String]) -> Result<usize, sqlx::Error> {
    let mut deleted = 0;
    for s in speakers {
        if has_voice_print(conn, s).await? {
            deleted += 1;
        }
        sqlx::query("DELETE FROM speaker_embeddings WHERE speaker_id = ?").bind(s).execute(&mut *conn).await?;
        sqlx::query("UPDATE speakers SET voiceprint = NULL, embedding_model = NULL WHERE id = ?")
            .bind(s)
            .execute(&mut *conn)
            .await?;
        let (used,): (i64,) = sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM transcripts WHERE speaker_id = ?1)
                  + (SELECT COUNT(*) FROM transcript_edits WHERE speaker_id = ?1)",
        )
        .bind(s)
        .fetch_one(&mut *conn)
        .await?;
        if used == 0 {
            sqlx::query("DELETE FROM speakers WHERE id = ?").bind(s).execute(&mut *conn).await?;
        }
    }
    Ok(deleted)
}

/// Deleted rows leave their text in free pages of the database file and in the
/// write-ahead log until something overwrites them. Rebuild the file and empty
/// the log so an erased name is not recoverable from either. Best effort.
pub async fn compact(conn: &mut SqliteConnection) {
    for sql in ["VACUUM", "PRAGMA wal_checkpoint(TRUNCATE)"] {
        if let Err(e) = sqlx::query(sql).execute(&mut *conn).await {
            log::warn!("erasure: {} failed: {}", sql, e);
        }
    }
}

pub struct RunResult {
    pub receipt: ErasureReceipt,
    /// Sessions whose outcome was blanked and needs a rewrite queued.
    pub rewrite_outcomes: Vec<String>,
    /// Sessions whose folder was rewritten: `meeting.md` is rebuilt from the database, so the host
    /// regenerates it for each once the rows are final.
    pub regenerate_markdown: Vec<String>,
}

/// Applies an erasure. `progress(done, total)` is called before the first
/// session and after each one. Files are handled with `roots` (the recordings
/// folders). Does not queue outcome rewrites (that needs the app); it returns
/// which sessions need one.
pub async fn run_erasure(
    pool: &SqlitePool,
    roots: &[PathBuf],
    query: &str,
    mode: ErasureMode,
    progress: impl Fn(usize, usize),
) -> Result<RunResult, String> {
    let needle = Needle::new(query).ok_or_else(|| TOO_SHORT.to_string())?;
    let _guard = RUNNING.lock().await;
    let db = |e: sqlx::Error| format!("The erasure failed: {}", e);

    let receipt_id = format!("erasure-{}", uuid::Uuid::new_v4());
    let mut regenerate: Vec<String> = Vec::new();
    let mut rewrite_outcomes: Vec<String> = Vec::new();
    let failures;
    {
        let mut conn = pool.acquire().await.map_err(db)?;
        // Free pages of deleted rows are overwritten, not just unlinked.
        let _ = sqlx::query("PRAGMA secure_delete = ON").execute(&mut *conn).await;

        let speakers = matching_speakers(&mut conn, &needle).await.map_err(db)?;
        let speaker_set: HashSet<String> = speakers.iter().cloned().collect();

        let mut targets: Vec<MeetingRow> = Vec::new();
        let mut held: Vec<MeetingRow> = Vec::new();
        for m in load_meetings(&mut conn).await.map_err(db)? {
            if !scan_meeting(&mut conn, &m, &needle, &speaker_set).await.map_err(db)?.matched {
                continue;
            }
            if m.held_at.is_some() {
                held.push(m);
            } else {
                targets.push(m);
            }
        }

        insert_receipt(&mut conn, &receipt_id, mode, &held).await.map_err(db)?;
        let total = targets.len();
        progress(0, total);

        let mut failed = 0;
        for (i, m) in targets.iter().enumerate() {
            let done = if mode == ErasureMode::DeleteSessions {
                delete_session(&mut conn, m).await.map(|_| {
                    if let Some(folder) = &m.folder_path {
                        // The stored path can be stale after a restore; find the folder by name.
                        match crate::settings::retention::resolve_session_folder(Path::new(folder), roots) {
                            Some(found) => {
                                if !files::delete_session_folder(&found, roots) {
                                    log::warn!("erasure: the folder of session {} was not removed", m.id);
                                }
                            }
                            None if Path::new(folder).exists() => {
                                log::warn!("erasure: the folder of session {} is outside the recordings folders", m.id)
                            }
                            None => log::warn!("erasure: the folder of session {} was not found on disk", m.id),
                        }
                    }
                    (0, 0)
                })
            } else {
                match apply_session(&mut conn, m, &needle, mode, &speaker_set, &receipt_id).await {
                    Ok(change) => {
                        if change.outcome_blanked {
                            rewrite_outcomes.push(m.id.clone());
                        }
                        if let Some(folder) = &m.folder_path {
                            let located = crate::settings::retention::resolve_session_folder(Path::new(folder), roots)
                                .unwrap_or_else(|| PathBuf::from(folder));
                            let report = files::rewrite_session_folder(&located, roots, &needle, &change.removed);
                            if let Some(new) = report.new_folder {
                                let _ = sqlx::query("UPDATE meetings SET folder_path = ? WHERE id = ?")
                                    .bind(new.to_string_lossy().to_string())
                                    .bind(&m.id)
                                    .execute(&mut *conn)
                                    .await;
                            }
                            regenerate.push(m.id.clone());
                        }
                        Ok((change.lines_removed, change.mentions_replaced))
                    }
                    Err(e) => Err(e),
                }
            };
            match done {
                Ok((lines, mentions)) => {
                    bump_receipt(&mut conn, &receipt_id, lines, mentions).await.map_err(db)?;
                }
                Err(e) => {
                    failed += 1;
                    log::error!("erasure: session {} could not be handled: {}", m.id, e);
                }
            }
            progress(i + 1, total);
        }
        failures = failed;

        let voice = delete_voice_prints(&mut conn, &speakers).await.map_err(db)?;
        let other = scrub_other_records(&mut conn, &needle, false).await.map_err(db)?;
        sqlx::query("UPDATE erasure_receipts SET voice_prints_deleted = ?, other_records_scrubbed = ?, complete = ? WHERE id = ?")
            .bind(voice as i64)
            .bind(other as i64)
            .bind((failures == 0) as i64)
            .bind(&receipt_id)
            .execute(&mut *conn)
            .await
            .map_err(db)?;

        compact(&mut conn).await;
        let _ = sqlx::query("PRAGMA secure_delete = OFF").execute(&mut *conn).await;
    }

    let receipt = get_receipt(pool, &receipt_id)
        .await
        .map_err(db)?
        .ok_or_else(|| "The receipt could not be read back".to_string())?;
    if failures > 0 {
        return Err(format!(
            "{} of the sessions could not be finished. Nothing was skipped silently: run it again to finish.",
            failures
        ));
    }
    Ok(RunResult { receipt, rewrite_outcomes, regenerate_markdown: regenerate })
}

#[cfg(test)]
mod quote_tests {
    use super::*;
    use crate::test_support::test_pool;

    async fn seed(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'Interview', 'now', 'now')")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO quotes (id, meeting_id, start_seconds, end_seconds, speaker_name, text, created_at)
             VALUES ('q1', 'm1', 1, 5, 'Maja Bergman', 'Maja Bergman said the export is hidden', 'now')",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn an_erasure_scrubs_the_name_from_a_saved_quote() {
        let pool = test_pool().await;
        seed(&pool).await;
        let needle = Needle::new("Maja Bergman").unwrap();
        let mut conn = pool.acquire().await.unwrap();

        let found = scrub_sources(&mut conn, "m1", &needle, true, &HashSet::new()).await.unwrap();
        assert_eq!(found, 2, "the quote's text and its speaker name");
        let (text,): (String,) = sqlx::query_as("SELECT text FROM quotes WHERE id = 'q1'").fetch_one(&mut *conn).await.unwrap();
        assert!(text.contains("Maja Bergman"), "a dry run writes nothing");

        scrub_sources(&mut conn, "m1", &needle, false, &HashSet::new()).await.unwrap();
        let (text, speaker): (String, Option<String>) =
            sqlx::query_as("SELECT text, speaker_name FROM quotes WHERE id = 'q1'").fetch_one(&mut *conn).await.unwrap();
        assert!(!text.contains("Maja") && !speaker.unwrap().contains("Maja"));
    }

    #[tokio::test]
    async fn deleting_a_session_deletes_its_quotes() {
        let pool = test_pool().await;
        seed(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        delete_session_rows(&mut conn, "m1").await.unwrap();
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM quotes").fetch_one(&mut *conn).await.unwrap();
        assert_eq!(n, 0);
    }
}
