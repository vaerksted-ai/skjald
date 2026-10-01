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
pub(crate) static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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
         UNION SELECT speaker_id FROM transcript_edits WHERE meeting_id = ?1 AND speaker_id IS NOT NULL",
    )
    .bind(meeting_id)
    .fetch_all(&mut *conn)
    .await?;
    for (speaker,) in present.into_iter().filter(|(s,)| speakers.contains(s)) {
        let placeholder = fresh_placeholder(conn, meeting_id).await?;
        for table in ["transcripts", "transcript_edits"] {
            sqlx::query(&format!("UPDATE {table} SET speaker_id = ? WHERE meeting_id = ? AND speaker_id = ?"))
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

    if mode == ErasureMode::RemoveLines {
        let lines = load_lines(&mut tx, &m.id).await?;
        for line in lines.iter().filter(|l| l.speaker().is_some_and(|s| speakers.contains(s))) {
            sqlx::query("DELETE FROM transcript_edits WHERE meeting_id = ? AND line_id = ?")
                .bind(&m.id)
                .bind(&line.id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM transcripts WHERE id = ?").bind(&line.id).execute(&mut *tx).await?;
            change.lines_removed += 1;
            change.removed.push(RemovedLine { text: line.text.clone(), start: line.start });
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
pub(crate) async fn delete_session_rows(conn: &mut SqliteConnection, meeting_id: &str) -> Result<(), sqlx::Error> {
    let mut tx = conn.begin().await?;
    sqlx::query(&format!("DELETE FROM webhook_deliveries WHERE {DELIVERY_WHERE}"))
        .bind(meeting_id)
        .execute(&mut *tx)
        .await?;
    for table in [
        "transcript_edits",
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
pub(crate) async fn compact(conn: &mut SqliteConnection) {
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
                        if !files::delete_session_folder(Path::new(folder), roots) {
                            log::warn!("erasure: the folder of session {} was not removed", m.id);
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
                            let report = files::rewrite_session_folder(Path::new(folder), roots, &needle, &change.removed);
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

    // meeting.md is rebuilt from the database, so it goes last, once the rows are final.
    for id in &regenerate {
        crate::meeting_markdown::regenerate_meeting_markdown(pool, id).await;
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
    Ok(RunResult { receipt, rewrite_outcomes })
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
struct ErasureProgress {
    done: usize,
    total: usize,
}

#[tauri::command]
pub async fn api_erasure_search(state: tauri::State<'_, crate::state::AppState>, query: String) -> Result<SearchResult, String> {
    search(state.db_manager.pool(), &query).await
}

/// Applies an erasure request. Emits `erasure-progress { done, total }`.
/// The name is used for this call only and is never stored or logged.
#[tauri::command]
pub async fn api_erasure_apply<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, crate::state::AppState>,
    query: String,
    mode: ErasureMode,
) -> Result<ErasureReceipt, String> {
    use tauri::{Emitter, Manager};
    let pool = state.db_manager.pool().clone();
    let roots = crate::retention::recordings_roots(&app).await;
    let emitter = app.clone();
    let run = run_erasure(&pool, &roots, &query, mode, move |done, total| {
        let _ = emitter.emit("erasure-progress", ErasureProgress { done, total });
    })
    .await?;

    // Outcomes that had content removed were blanked; write them again now.
    let (mut queued, mut blanked) = (0, 0);
    for id in &run.rewrite_outcomes {
        match crate::api::session_commands::api_write_outcome(app.clone(), app.state::<crate::state::AppState>(), id.clone(), None)
            .await
        {
            Ok(_) => queued += 1,
            Err(e) => {
                blanked += 1;
                log::warn!("erasure: outcome of {} not rewritten, left blank: {}", id, e);
            }
        }
    }
    if !run.rewrite_outcomes.is_empty() {
        set_outcome_results(&pool, &run.receipt.id, queued, blanked)
            .await
            .map_err(|e| format!("Failed to save the receipt: {}", e))?;
    }
    get_receipt(&pool, &run.receipt.id)
        .await
        .map_err(|e| format!("Failed to read the receipt: {}", e))?
        .ok_or_else(|| "The receipt could not be read back".to_string())
}

#[tauri::command]
pub async fn api_list_erasure_receipts(state: tauri::State<'_, crate::state::AppState>) -> Result<Vec<ErasureReceipt>, String> {
    list_receipts(state.db_manager.pool()).await.map_err(|e| format!("Failed to load receipts: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::recording_extras::{
        ConsentParticipant, ConsentRecord, RecordingExtras, RecordingExtrasRepository, TypedNote,
    };
    use crate::database::repositories::speaker::SpeakersRepository;
    use crate::database::repositories::speaker_embeddings::SpeakerEmbeddingsRepository;
    use crate::database::repositories::transcript_edit::TranscriptEditsRepository;
    use crate::database::repositories::webhook::WebhooksRepository;
    use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
    use crate::test_support::test_pool;
    use std::sync::{Arc, Mutex};

    const NAME: &str = "Bergman";

    struct Fixture {
        root: PathBuf,
    }

    impl Fixture {
        fn folder(&self, name: &str) -> PathBuf {
            self.root.join(name)
        }
    }

    fn tmp_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skjald-erasure-run-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn meeting(pool: &SqlitePool, root: &Path, id: &str, title: &str, folder: &str, day: u32) {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("audio.mp4"), b"audio bytes").unwrap();
        std::fs::write(
            dir.join("transcripts.json"),
            serde_json::json!({"segments": [
                {"id": "s1", "text": "I am Bergman, ship it", "audio_start_time": 1.0},
                {"id": "s2", "text": "Bergman is right", "audio_start_time": 5.0},
                {"id": "s3", "text": "Unrelated", "audio_start_time": 9.0},
            ]})
            .to_string(),
        )
        .unwrap();
        std::fs::write(dir.join("metadata.json"), format!(r#"{{"meeting_name":"{title}"}}"#)).unwrap();
        std::fs::write(dir.join("meeting.md"), format!("# {title}\n\nBergman")).unwrap();
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, started_at, folder_path) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(title)
        .bind(format!("2026-09-{day:02}T10:00:00+00:00"))
        .bind(format!("2026-09-{day:02}T10:00:00+00:00"))
        .bind(format!("2026-09-{day:02}T10:00:00+00:00"))
        .bind(dir.to_string_lossy().to_string())
        .execute(pool)
        .await
        .unwrap();
    }

    /// Lines: l1 is Bergman's, l2 mentions her, l3 is Jonas's (corrected to mention her).
    async fn lines(pool: &SqlitePool, id: &str) {
        for (suffix, text, start, speaker) in [
            ("l1", "I am Bergman, ship it", 1.0, "sp-bergman"),
            ("l2", "Bergman is right", 5.0, "sp-jonas"),
            ("l3", "Unrelated", 9.0, "sp-jonas"),
        ] {
            sqlx::query(
                "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, speaker_id)
                 VALUES (?, ?, ?, '2026-09-01T10:00:00+00:00', ?, ?, ?)",
            )
            .bind(format!("{id}-{suffix}"))
            .bind(id)
            .bind(text)
            .bind(start)
            .bind(start + 2.0)
            .bind(speaker)
            .execute(pool)
            .await
            .unwrap();
        }
        // Corrections: an overlay on her own line (keeps the original beside it), and one on Jonas's.
        TranscriptEditsRepository::set(pool, id, &format!("{id}-l1"), Some("I am Bergman, ship it now"), None).await.unwrap();
        TranscriptEditsRepository::set(pool, id, &format!("{id}-l3"), Some("Ask Bergman about it"), None).await.unwrap();
    }

    /// Everything a session keeps that can hold the name.
    async fn extras(pool: &SqlitePool, id: &str) {
        RecordingExtrasRepository::save(
            pool,
            id,
            &RecordingExtras {
                consent: Some(ConsentRecord {
                    announced_at: "2026-09-01T10:00:00+00:00".into(),
                    region: "DE".into(),
                    language: "de".into(),
                    wording: "We record.".into(),
                    strict: true,
                    participants: vec![
                        ConsentParticipant { name: "Anna Bergman".into(), agreed: true },
                        ConsentParticipant { name: "Jonas".into(), agreed: true },
                    ],
                }),
                notes: vec![TypedNote { t: 3.0, text: "Call Bergman back".into() }],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO meeting_notes (meeting_id, notes_markdown, notes_json, created_at, updated_at) VALUES (?, 'Notes on Bergman', '[{\"text\":\"Bergman\"}]', 'x', 'x')")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result, result_backup, error, metadata)
             VALUES (?, 'completed', 'x', 'x', ?, ?, 'failed once for Bergman', '{\"who\":\"Bergman\"}')",
        )
        .bind(id)
        .bind(r#"{"markdown":"Summary: Bergman decided to ship.","summary_json":[{"content":[{"text":"Bergman"}]}]}"#)
        .bind(r#"{"markdown":"older Bergman"}"#)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO transcript_chunks (meeting_id, meeting_name, transcript_text, model, model_name, created_at) VALUES (?, 'Call with Bergman', 'Anna Bergman: I am Bergman, ship it', 'builtin-ai', 'gemma', 'x')")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
        let hook = WebhooksRepository::create_destination(pool, "Maskin", "https://hooks.maskin.ai/in", None, true, true)
            .await
            .unwrap();
        let d = WebhookDeliveriesRepository::create_pending_for_meeting(
            pool,
            &hook.id,
            "outcome.created",
            r#"{"outcome":{"summary":"Bergman decided"},"transcript":[{"speaker":"Anna Bergman","text":"I am Bergman"}]}"#,
            "full_content",
            Some(id),
        )
        .await
        .unwrap();
        WebhookDeliveriesRepository::record_attempt(pool, &d.id, "failed", 1, None, Some("Bergman not found"), Some(404), Some("no Bergman here"))
            .await
            .unwrap();
        // transcription.completed ties to the meeting only through its payload.
        WebhookDeliveriesRepository::create_pending(
            pool,
            &hook.id,
            "transcription.completed",
            &format!(r#"{{"meeting_id":"{id}","meeting_title":"Bergman","transcript_text":"I am Bergman"}}"#),
            "full_content",
        )
        .await
        .unwrap();
    }

    /// Three sessions with her in them (m1, m2, and optionally a held m3), one without (m4).
    async fn fixture(pool: &SqlitePool, with_held: bool) -> Fixture {
        let root = tmp_root();
        SpeakersRepository::create_speaker(pool, "sp-bergman", "Anna Bergman").await.unwrap();
        SpeakersRepository::create_speaker(pool, "sp-jonas", "Jonas").await.unwrap();
        sqlx::query("UPDATE speakers SET voiceprint = X'0102030405060708', embedding_model = 'titanet' WHERE id = 'sp-bergman'")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO dictations (id, text, created_at) VALUES ('d1', 'email Bergman about it', 'x'), ('d2', 'nothing', 'x')")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO dictionary (id, term, source, first_seen, last_seen, misheard) VALUES ('t1', 'Bergman', 'dictation', 'x', 'x', NULL), ('t2', 'Kubernetes', 'dictation', 'x', 'x', 'Bergman-netes')")
            .execute(pool)
            .await
            .unwrap();

        let mut ids = vec![("m1", "Standup with Bergman", "Standup Bergman", 5), ("m2", "Roadmap", "Roadmap", 6)];
        if with_held {
            ids.push(("m3", "Evidence: Bergman dispute", "Evidence", 7));
        }
        for (id, title, folder, day) in ids {
            meeting(pool, &root, id, title, folder, day).await;
            lines(pool, id).await;
            extras(pool, id).await;
            SpeakerEmbeddingsRepository::upsert_sample(pool, &format!("emb-{id}"), "sp-bergman", id, &[1, 2, 3, 4], "titanet")
                .await
                .unwrap();
        }
        if with_held {
            sqlx::query("UPDATE meetings SET held_at = '2026-09-08T00:00:00+00:00' WHERE id = 'm3'").execute(pool).await.unwrap();
        }
        // An unrelated session.
        meeting(pool, &root, "m4", "Planning", "Planning", 9).await;
        sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, speaker_id) VALUES ('m4-l1', 'm4', 'Nothing to see', 'x', 1, 'sp-jonas')")
            .execute(pool)
            .await
            .unwrap();
        // The file fixtures name her in every meeting folder; m4's must not.
        std::fs::write(root.join("Planning/transcripts.json"), r#"{"segments":[{"text":"Nothing to see"}]}"#).unwrap();
        std::fs::write(root.join("Planning/meeting.md"), "# Planning").unwrap();
        std::fs::write(root.join("Planning/metadata.json"), r#"{"meeting_name":"Planning"}"#).unwrap();
        Fixture { root }
    }

    /// Every text column of every table, for `needle` (ASCII case-insensitive).
    async fn rows_containing(pool: &SqlitePool, needle: &str) -> Vec<String> {
        let tables: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
                .fetch_all(pool)
                .await
                .unwrap();
        let mut found = Vec::new();
        for (table,) in tables {
            let cols: Vec<(i64, String, String)> = sqlx::query_as(&format!("SELECT cid, name, type FROM pragma_table_info('{table}')"))
                .fetch_all(pool)
                .await
                .unwrap();
            for (_, col, _) in cols {
                let (n,): (i64,) =
                    sqlx::query_as(&format!("SELECT COUNT(*) FROM \"{table}\" WHERE CAST(\"{col}\" AS TEXT) LIKE ?"))
                        .bind(format!("%{needle}%"))
                        .fetch_one(pool)
                        .await
                        .unwrap();
                if n > 0 {
                    found.push(format!("{table}.{col} ({n})"));
                }
            }
        }
        found
    }

    async fn count(pool: &SqlitePool, sql: &str) -> i64 {
        sqlx::query_as::<_, (i64,)>(sql).fetch_one(pool).await.unwrap().0
    }

    async fn run(pool: &SqlitePool, fx: &Fixture, query: &str, mode: ErasureMode) -> RunResult {
        run_erasure(pool, &[fx.root.clone()], query, mode, |_, _| {}).await.unwrap()
    }

    #[tokio::test]
    async fn search_counts_lines_mentions_voice_prints_and_flags_holds() {
        let pool = test_pool().await;
        fixture(&pool, true).await;

        let r = search(&pool, "  bergman ").await.unwrap();

        assert_eq!(r.query, "bergman");
        let ids: Vec<&str> = r.matches.iter().map(|m| m.meeting_id.as_str()).collect();
        assert_eq!(ids, vec!["m3", "m2", "m1"], "newest first; the unrelated session is not a match");
        assert!(r.matches[0].held && !r.matches[1].held && !r.matches[2].held);
        // One line is hers per session; the rest of the mentions are elsewhere.
        assert!(r.matches.iter().all(|m| m.line_count == 1), "{:?}", r.matches);
        assert_eq!(r.total_lines, 3);
        // Title (m1 and m3), the other speaker's line and its correction, notes, consent, outcome, payloads, ...
        assert!(r.matches[2].mention_count >= 10, "{:?}", r.matches[2]);
        assert_eq!(r.voice_prints, 1);
        // Dictations ("email Bergman...") and vocabulary (a term and a misheard form).
        assert_eq!(r.other_mentions, 3);

        // Search never changes anything.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM erasure_receipts").await, 0);
        assert!(!rows_containing(&pool, NAME).await.is_empty());

        assert!(search(&pool, "B").await.is_err());
        assert!(search(&pool, "  ").await.is_err());
        assert!(search(&pool, "Nobody").await.unwrap().matches.is_empty());
    }

    #[tokio::test]
    async fn search_and_scrub_match_danish_names() {
        let pool = test_pool().await;
        let root = tmp_root();
        meeting(&pool, &root, "m1", "Møde med SØREN Ærø", "Moede", 5).await;
        sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time) VALUES ('a', 'm1', 'Hej søren og Sørensen', 'x', 1)")
            .execute(&pool)
            .await
            .unwrap();

        let r = search(&pool, "Søren").await.unwrap();
        assert_eq!(r.matches.len(), 1);
        assert_eq!(r.matches[0].mention_count, 2, "title + one word, not Sørensen");
        assert_eq!(search(&pool, "ærø").await.unwrap().matches.len(), 1);

        run_erasure(&pool, &[root.clone()], "Søren", ErasureMode::Replace, |_, _| {}).await.unwrap();
        let (title,): (String,) = sqlx::query_as("SELECT title FROM meetings WHERE id = 'm1'").fetch_one(&pool).await.unwrap();
        let (t,): (String,) = sqlx::query_as("SELECT transcript FROM transcripts").fetch_one(&pool).await.unwrap();
        assert_eq!(title, "Møde med [removed] Ærø");
        assert_eq!(t, "Hej [removed] og Sørensen");
    }

    #[tokio::test]
    async fn replace_keeps_the_lines_under_a_placeholder_and_scrubs_the_name_everywhere() {
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();

        let run = run_erasure(&pool, &[fx.root.clone()], NAME, ErasureMode::Replace, move |d, t| sink.lock().unwrap().push((d, t)))
            .await
            .unwrap();
        let r = &run.receipt;

        assert_eq!(*events.lock().unwrap(), vec![(0, 2), (1, 2), (2, 2)]);
        assert_eq!((r.mode, r.sessions_acted, r.lines_removed), (ErasureMode::Replace, 2, 0));
        assert!(r.mentions_replaced >= 20, "{}", r.mentions_replaced);
        assert_eq!(r.voice_prints_deleted, 1);
        assert_eq!(r.other_records_scrubbed, 3);
        assert!(r.skipped_held.is_empty() && r.complete);
        assert!(run.rewrite_outcomes.is_empty(), "replace keeps the outcome, scrubbed");

        // The lines stay, on a neutral speaker; the overlay's speaker is neutral too.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm1'").await, 3);
        let (name, voiceprint): (String, Option<Vec<u8>>) = sqlx::query_as(
            "SELECT s.display_name, s.voiceprint FROM transcripts t JOIN speakers s ON s.id = t.speaker_id WHERE t.id = 'm1-l1'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(name, "Speaker 1");
        assert_eq!(voiceprint, None);
        // Not linked across sessions.
        let (a, b): (String, String) = sqlx::query_as(
            "SELECT (SELECT speaker_id FROM transcripts WHERE id = 'm1-l1'), (SELECT speaker_id FROM transcripts WHERE id = 'm2-l1')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_ne!(a, b);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speakers WHERE display_name LIKE '%Bergman%'").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speaker_embeddings").await, 0);

        // Overlay text was scrubbed, not kept.
        let (edit,): (String,) = sqlx::query_as("SELECT text FROM transcript_edits WHERE line_id = 'm1-l3'").fetch_one(&pool).await.unwrap();
        assert_eq!(edit, "Ask [removed] about it");

        // The name is nowhere in the database.
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
        // Nor in the folders' text files; audio is untouched.
        for dir in ["Standup [removed]", "Roadmap"] {
            for file in ["transcripts.json", "metadata.json", "meeting.md"] {
                let text = std::fs::read_to_string(fx.folder(dir).join(file)).unwrap();
                assert!(!text.contains(NAME), "{dir}/{file}: {text}");
            }
            assert_eq!(std::fs::read(fx.folder(dir).join("audio.mp4")).unwrap(), b"audio bytes");
        }
        // The folder named after her was renamed and the database follows.
        assert!(!fx.folder("Standup Bergman").exists());
        let (folder,): (String,) = sqlx::query_as("SELECT folder_path FROM meetings WHERE id = 'm1'").fetch_one(&pool).await.unwrap();
        assert_eq!(PathBuf::from(folder), fx.folder("Standup [removed]"));

        // The unrelated session is untouched.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm4' AND transcript = 'Nothing to see'").await, 1);
        assert_eq!(std::fs::read_to_string(fx.folder("Planning").join("meeting.md")).unwrap(), "# Planning");

        // The receipt was saved, and holds no name.
        let saved = list_receipts(&pool).await.unwrap();
        assert_eq!(saved, vec![r.clone()]);

        // The audit trail of a touched session says so, with counts only.
        let trail = super::super::audit::build_trail(&pool, "m1").await.unwrap();
        let erased: Vec<_> = trail.iter().filter(|e| e.kind == super::super::audit::AuditKind::Erased).collect();
        assert_eq!(erased.len(), 1);
        assert_eq!(erased[0].detail["mode"], "replace");
        assert!(erased[0].detail["mentionsReplaced"].as_i64().unwrap() > 0);
    }

    #[tokio::test]
    async fn a_removed_person_leaves_the_stored_attendee_list_and_the_others_stay() {
        use crate::database::repositories::recording_extras::CalendarEventLink;
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;
        for (id, names) in [("m1", ["Anna Bergman", "Jonas"]), ("m4", ["Jonas", "Mette"])] {
            CalendarEventLink::parse("evt-1", "apple").unwrap().with_attendees(&names).store(&pool, id).await.unwrap();
        }
        let found = search(&pool, NAME).await.unwrap();
        assert!(found.matches.iter().any(|m| m.meeting_id == "m1"));
        assert!(!found.matches.iter().any(|m| m.meeting_id == "m4"), "a session without her is not a match");

        run(&pool, &fx, NAME, ErasureMode::Replace).await;

        // Her name is gone from the list (a scrubbed entry is not offered as a name), his stays.
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
        let m1 = CalendarEventLink::load(&pool, "m1").await.unwrap().unwrap();
        assert_eq!(m1.attendees, vec!["Jonas".to_string()]);
        // A session she is not in is untouched.
        let m4 = CalendarEventLink::load(&pool, "m4").await.unwrap().unwrap();
        assert_eq!(m4.attendees, vec!["Jonas".to_string(), "Mette".to_string()]);
    }

    #[tokio::test]
    async fn replace_is_idempotent() {
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;
        run(&pool, &fx, NAME, ErasureMode::Replace).await;

        let again = run(&pool, &fx, NAME, ErasureMode::Replace).await.receipt;

        assert_eq!(
            (again.sessions_acted, again.lines_removed, again.mentions_replaced, again.voice_prints_deleted, again.other_records_scrubbed),
            (0, 0, 0, 0, 0)
        );
        assert!(again.complete);
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm1'").await, 3);
    }

    #[tokio::test]
    async fn remove_lines_deletes_her_rows_and_overlay_and_blanks_outcomes_for_a_rewrite() {
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;

        let run = run(&pool, &fx, NAME, ErasureMode::RemoveLines).await;
        let r = &run.receipt;

        assert_eq!((r.sessions_acted, r.lines_removed), (2, 2));
        assert_eq!(r.voice_prints_deleted, 1);
        let mut rewrite = run.rewrite_outcomes.clone();
        rewrite.sort();
        assert_eq!(rewrite, vec!["m1".to_string(), "m2".to_string()]);

        // Her lines are gone for good, with the correction that sat on one of them.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE id IN ('m1-l1', 'm2-l1')").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcript_edits WHERE line_id IN ('m1-l1', 'm2-l1')").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm1'").await, 2);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speakers WHERE id = 'sp-bergman'").await, 0);

        // The old outcome and its input are gone, marked so the session says why.
        let (result, backup, status, error): (Option<String>, Option<String>, String, Option<String>) =
            sqlx::query_as("SELECT result, result_backup, status, error FROM summary_processes WHERE meeting_id = 'm1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((result, backup, status.as_str()), (None, None, "failed"));
        assert!(error.unwrap().contains("Write it again"));
        let (chunk,): (String,) = sqlx::query_as("SELECT transcript_text FROM transcript_chunks WHERE meeting_id = 'm1'").fetch_one(&pool).await.unwrap();
        assert_eq!(chunk, "");

        // Mentions elsewhere were scrubbed too, and nothing of her is left.
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
        // ...including her lines in the files.
        let t = std::fs::read_to_string(fx.folder("Roadmap").join("transcripts.json")).unwrap();
        assert!(!t.contains("I am") && !t.contains(NAME), "{t}");
        assert!(t.contains("Unrelated"));
        let md = std::fs::read_to_string(fx.folder("Roadmap").join("meeting.md")).unwrap();
        assert!(!md.contains("ship it") && !md.contains(NAME), "{md}");
    }

    #[tokio::test]
    async fn delete_sessions_removes_rows_folders_deliveries_and_voice_prints() {
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;

        let r = run(&pool, &fx, NAME, ErasureMode::DeleteSessions).await.receipt;

        assert_eq!((r.sessions_acted, r.lines_removed), (2, 0));
        assert_eq!(r.voice_prints_deleted, 1);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM meetings").await, 1);
        for table in [
            "transcripts",
            "transcript_edits",
            "transcript_chunks",
            "summary_processes",
            "meeting_notes",
            "meeting_typed_notes",
            "meeting_consent",
        ] {
            let n = count(&pool, &format!("SELECT COUNT(*) FROM {table} WHERE meeting_id != 'm4'")).await;
            assert_eq!(n, 0, "{table}");
        }
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM webhook_deliveries").await, 0, "including transcription.completed");
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speaker_embeddings").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speakers WHERE id = 'sp-bergman'").await, 0);
        assert!(!fx.folder("Standup Bergman").exists() && !fx.folder("Roadmap").exists());
        assert!(fx.folder("Planning").join("audio.mp4").exists());
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_session_on_hold_is_skipped_in_every_mode() {
        for mode in [ErasureMode::Replace, ErasureMode::RemoveLines, ErasureMode::DeleteSessions] {
            let pool = test_pool().await;
            let fx = fixture(&pool, true).await;
            let before_text = std::fs::read_to_string(fx.folder("Evidence").join("transcripts.json")).unwrap();

            let run = run(&pool, &fx, NAME, mode).await;
            let r = &run.receipt;

            assert_eq!(r.sessions_acted, 2, "{mode:?}");
            assert_eq!(r.skipped_held, vec![HeldSession { meeting_id: "m3".into(), title: "Evidence: Bergman dispute".into() }], "{mode:?}");
            assert!(!run.rewrite_outcomes.contains(&"m3".to_string()));

            // Untouched: rows, overlay, outcome, files, folder.
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm3'").await, 3, "{mode:?}");
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'm3' AND speaker_id = 'sp-bergman'").await, 1);
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcript_edits WHERE meeting_id = 'm3'").await, 2);
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM summary_processes WHERE meeting_id = 'm3' AND result LIKE '%Bergman%'").await, 1);
            let (title,): (String,) = sqlx::query_as("SELECT title FROM meetings WHERE id = 'm3'").fetch_one(&pool).await.unwrap();
            assert_eq!(title, "Evidence: Bergman dispute");
            assert_eq!(std::fs::read_to_string(fx.folder("Evidence").join("transcripts.json")).unwrap(), before_text);
            assert!(fx.folder("Evidence").join("audio.mp4").exists());

            // Her voice keeps its row (and name) for the held session, but the voice print itself is gone.
            let (vp, n): (Option<Vec<u8>>, String) =
                sqlx::query_as("SELECT voiceprint, display_name FROM speakers WHERE id = 'sp-bergman'").fetch_one(&pool).await.unwrap();
            assert_eq!((vp, n.as_str()), (None, "Anna Bergman"));
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM speaker_embeddings").await, 0);
            assert_eq!(r.voice_prints_deleted, 1);

            // Nothing outside the held session mentions her any more.
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM meetings WHERE id != 'm3' AND title LIKE '%Bergman%'").await, 0);

            // The held session's audit trail records that the request skipped it.
            let trail = super::super::audit::build_trail(&pool, "m3").await.unwrap();
            let skipped = trail.iter().find(|e| e.kind == super::super::audit::AuditKind::Erased).unwrap();
            assert_eq!(skipped.detail["held"], true);

            // Running again does not touch it either, and finds nothing else.
            let again = run_erasure(&pool, &[fx.root.clone()], NAME, mode, |_, _| {}).await.unwrap().receipt;
            assert_eq!((again.sessions_acted, again.voice_prints_deleted), (0, 0), "{mode:?}");
            assert_eq!(again.skipped_held.len(), 1);
        }
    }

    #[tokio::test]
    async fn the_receipt_stores_no_name_and_lists_receipts_newest_first() {
        let pool = test_pool().await;
        let fx = fixture(&pool, true).await;
        let first = run(&pool, &fx, NAME, ErasureMode::Replace).await.receipt;
        let second = run(&pool, &fx, NAME, ErasureMode::Replace).await.receipt;

        let all = list_receipts(&pool).await.unwrap();
        assert_eq!(all.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec![second.id.as_str(), first.id.as_str()]);

        // Neither receipts nor the per-session record hold the searched name.
        for table in ["erasure_receipts", "meeting_erasures"] {
            let cols: Vec<(String,)> = sqlx::query_as(&format!("SELECT name FROM pragma_table_info('{table}')")).fetch_all(&pool).await.unwrap();
            for (col,) in cols {
                let n = count(&pool, &format!("SELECT COUNT(*) FROM {table} WHERE CAST({col} AS TEXT) LIKE '%{NAME}%'")).await;
                assert_eq!(n, 0, "{table}.{col}");
            }
        }
        // The held session's title is looked up when shown, and reads as removed once it is gone.
        assert_eq!(all[1].skipped_held[0].title, "Evidence: Bergman dispute");
        sqlx::query("DELETE FROM meetings WHERE id = 'm3'").execute(&pool).await.unwrap();
        assert_eq!(list_receipts(&pool).await.unwrap()[1].skipped_held[0].title, "Session removed");
    }

    #[tokio::test]
    async fn a_failing_session_leaves_the_receipt_incomplete_and_a_rerun_finishes_it() {
        let pool = test_pool().await;
        let fx = fixture(&pool, false).await;
        // Make one session's transaction fail: a trigger that rejects updates to its transcripts.
        sqlx::query("CREATE TRIGGER block BEFORE UPDATE ON transcripts WHEN NEW.meeting_id = 'm2' BEGIN SELECT RAISE(ABORT, 'blocked'); END")
            .execute(&pool)
            .await
            .unwrap();

        let err = run_erasure(&pool, &[fx.root.clone()], NAME, ErasureMode::Replace, |_, _| {}).await.err().unwrap();
        assert!(err.contains("run it again"), "{err}");
        let partial = list_receipts(&pool).await.unwrap().remove(0);
        assert!(!partial.complete);
        assert_eq!(partial.sessions_acted, 1);
        // m2 was rolled back whole: still fully as it was.
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM meetings WHERE id = 'm2' AND title = 'Roadmap'").await, 1);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM transcripts WHERE speaker_id = 'sp-bergman' AND meeting_id = 'm2'").await, 1);

        sqlx::query("DROP TRIGGER block").execute(&pool).await.unwrap();
        let done = run(&pool, &fx, NAME, ErasureMode::Replace).await.receipt;
        assert!(done.complete);
        assert_eq!(done.sessions_acted, 1, "only what was left");
        assert_eq!(rows_containing(&pool, NAME).await, Vec::<String>::new());
    }
}
