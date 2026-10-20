//! Synced objects and the local tables they live in: the one place that knows how a `meeting`, an
//! `outcome`, a tick set, a chunk of transcript lines, a correction, a note, a quote, a tag and the
//! markers become fields of a [`Doc`], and how a merged [`Doc`] becomes rows again.
//!
//! Reading never writes anything the person would notice (a tag may get its stable id). Writing never
//! goes through the repositories, so applying a remote change cannot journal itself and loop; it is
//! plain SQL inside the caller's transaction. Audio, voice prints, calendar tokens, consent records and
//! the legacy `meeting_notes` table are not here and never will be: see docs/SYNC_DESIGN.md section 3.

use super::doc::{Doc, Local};
use super::hlc::Hlc;
use super::journal::{ids, ObjectKind, LINES_PER_CHUNK};
use super::store;
use serde_json::{json, Value};
use sqlx::{Row, SqliteConnection};
use std::collections::BTreeMap;

/// The speaker id of the person's own voice (a fixed row, never given a voice print).
const ME_SPEAKER_ID: &str = "speaker-me";

/// Which object an id names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sub {
    Meeting,
    Outcome,
    Ticks,
    Markers,
    Gaps,
    Lines(usize),
    Edits(String),
    Typed(String),
    Quote(String),
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub kind: ObjectKind,
    pub object_id: String,
    /// The meeting the object belongs to (the meeting itself for a `meeting`); `None` for a tag.
    pub meeting_id: Option<String>,
    pub sub: Sub,
    /// The transcript generation a `lines` chunk belongs to (`None`: the first; see sync::generation).
    pub gen: Option<Hlc>,
}

impl Address {
    /// Reads `(kind, object_id)` as the journal and the service spell them. `None` for a kind or an id
    /// this build does not know (the record is kept by the inbox, never dropped).
    pub fn parse(kind: &str, object_id: &str) -> Option<Address> {
        let kind = ObjectKind::parse(kind)?;
        let mk = |meeting: &str, sub: Sub| Some(Address { kind, object_id: object_id.to_string(), meeting_id: Some(meeting.to_string()), sub, gen: None });
        match kind {
            ObjectKind::Tag => (object_id.starts_with("tag-") && !object_id.contains('/'))
                .then(|| Address { kind, object_id: object_id.to_string(), meeting_id: None, sub: Sub::Tag, gen: None }),
            ObjectKind::Meeting => (!object_id.is_empty() && !object_id.contains('/')).then(|| ()).and_then(|_| mk(object_id, Sub::Meeting)),
            ObjectKind::Notes => None, // the legacy `meeting_notes` table is not synced
            _ => {
                let mut parts = object_id.splitn(3, '/');
                let meeting = parts.next().filter(|m| !m.is_empty())?;
                let what = parts.next()?;
                let rest = parts.next();
                match (kind, what, rest) {
                    (ObjectKind::Outcome, "outcome", None) => mk(meeting, Sub::Outcome),
                    (ObjectKind::Ticks, "ticks", None) => mk(meeting, Sub::Ticks),
                    (ObjectKind::Markers, "markers", None) => mk(meeting, Sub::Markers),
                    (ObjectKind::Gaps, "gaps", None) => mk(meeting, Sub::Gaps),
                    (ObjectKind::Lines, "lines", Some(rest)) => {
                        // `<n>` (the first generation) or `g<clock>/<n>` (a later one).
                        let (gen, n) = match rest.split_once('/') {
                            Some((g, n)) => (Some(g.strip_prefix('g')?.parse::<Hlc>().ok()?), n),
                            None => (None, rest),
                        };
                        let mut a = mk(meeting, Sub::Lines(n.parse().ok()?))?;
                        a.gen = gen;
                        Some(a)
                    }
                    (ObjectKind::Edits, "edits", Some(l)) => mk(meeting, Sub::Edits(l.to_string())),
                    (ObjectKind::Typed, "typed", Some(i)) => mk(meeting, Sub::Typed(i.to_string())),
                    (ObjectKind::Quotes, "quote", Some(i)) => mk(meeting, Sub::Quote(i.to_string())),
                    _ => None,
                }
            }
        }
    }

    pub fn is_meeting(&self) -> bool {
        self.sub == Sub::Meeting
    }

    /// What the field named `text` of this kind keeps the losers of (the note text).
    pub fn others_field(&self) -> Option<&'static str> {
        matches!(self.sub, Sub::Typed(_)).then_some("text")
    }
}

/// Whether the service can store this object id (1 to 128 characters of `[A-Za-z0-9_.:/-]`).
pub fn id_is_syncable(object_id: &str) -> bool {
    !object_id.is_empty() && object_id.len() <= 128 && object_id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:/-".contains(&b))
}

// ---- Small helpers -----------------------------------------------------------------------------

fn opt_str(row: &sqlx::sqlite::SqliteRow, col: &str) -> Result<Value, sqlx::Error> {
    Ok(row.try_get::<Option<String>, _>(col)?.map(Value::String).unwrap_or(Value::Null))
}

fn opt_f64(row: &sqlx::sqlite::SqliteRow, col: &str) -> Result<Value, sqlx::Error> {
    Ok(row.try_get::<Option<f64>, _>(col)?.and_then(|n| serde_json::Number::from_f64(n)).map(Value::Number).unwrap_or(Value::Null))
}

fn as_opt_str(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::to_string)
}

async fn meeting_exists(conn: &mut SqliteConnection, id: &str) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, i64>("SELECT 1 FROM meetings WHERE id = ?").bind(id).fetch_optional(conn).await?.is_some())
}

// ---- Speakers ---------------------------------------------------------------------------------

fn is_generic_label(name: &str) -> bool {
    let n = name.trim();
    n.strip_prefix("Speaker ").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

/// The name a line shows for its speaker: the display name as text. The person's own voice is "Me".
async fn speaker_name(conn: &mut SqliteConnection, speaker_id: Option<&str>) -> Result<Value, sqlx::Error> {
    let Some(id) = speaker_id else { return Ok(Value::Null) };
    if id == ME_SPEAKER_ID {
        return Ok(json!("Me"));
    }
    let name: Option<String> = sqlx::query_scalar("SELECT display_name FROM speakers WHERE id = ?").bind(id).fetch_optional(conn).await?;
    Ok(name.map(Value::String).unwrap_or(Value::Null))
}

/// The local speaker for a name that arrived as text, with NO voice print (voice prints never leave
/// a device, so a voice named elsewhere is not recognised here). "Me" is this device's own voice.
/// A generic label ("Speaker 2") gets a speaker of its own per meeting, so naming it later renames it
/// in that meeting only; a real name reuses the speaker of that name this device already has.
pub(crate) async fn speaker_for_name_pub(conn: &mut SqliteConnection, meeting_id: &str, name: &str) -> Result<String, sqlx::Error> {
    speaker_for_name(conn, meeting_id, name).await
}

async fn speaker_for_name(conn: &mut SqliteConnection, meeting_id: &str, name: &str) -> Result<String, sqlx::Error> {
    let name = name.trim();
    if name.eq_ignore_ascii_case("me") {
        return Ok(ME_SPEAKER_ID.to_string());
    }
    let now = chrono::Utc::now();
    if is_generic_label(name) {
        use sha2::{Digest, Sha256};
        let id = format!("speaker-sync-{}", hex::encode(&Sha256::digest(format!("{meeting_id}\u{0}{name}").as_bytes())[..10]));
        sqlx::query("INSERT OR IGNORE INTO speakers (id, display_name, voiceprint, embedding_model, created_at, updated_at) VALUES (?, ?, NULL, NULL, ?, ?)")
            .bind(&id)
            .bind(name)
            .bind(now)
            .bind(now)
            .execute(&mut *conn)
            .await?;
        return Ok(id);
    }
    let existing: Option<String> = sqlx::query_scalar(
        "SELECT id FROM speakers WHERE LOWER(TRIM(display_name)) = LOWER(?) AND id != ? ORDER BY (voiceprint IS NULL), created_at LIMIT 1",
    )
    .bind(name)
    .bind(ME_SPEAKER_ID)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = existing {
        return Ok(id);
    }
    let id = format!("speaker-sync-{}", uuid::Uuid::new_v4().simple());
    sqlx::query("INSERT INTO speakers (id, display_name, voiceprint, embedding_model, created_at, updated_at) VALUES (?, ?, NULL, NULL, ?, ?)")
        .bind(&id)
        .bind(name)
        .bind(now)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    Ok(id)
}

// ---- Duration (the hour cap counts it) ---------------------------------------------------------

fn parse_time(s: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&chrono::Utc))
}

/// Seconds of meeting. From the recorded start and end when there are both; otherwise the larger of
/// what was synced before and what the transcript says (so it only ever grows, and two devices agree).
pub async fn duration_seconds(conn: &mut SqliteConnection, meeting_id: &str) -> Result<i64, sqlx::Error> {
    let row = sqlx::query("SELECT started_at, ended_at FROM meetings WHERE id = ?").bind(meeting_id).fetch_optional(&mut *conn).await?;
    if let Some(row) = row {
        let start = row.try_get::<Option<String>, _>("started_at")?.as_deref().and_then(parse_time);
        let end = row.try_get::<Option<String>, _>("ended_at")?.as_deref().and_then(parse_time);
        if let (Some(s), Some(e)) = (start, end) {
            return Ok((e - s).num_seconds().max(0));
        }
    }
    let stored = store::meeting_duration(conn, meeting_id).await?.unwrap_or(0.0);
    let transcript: Option<f64> = sqlx::query_scalar("SELECT MAX(COALESCE(audio_end_time, audio_start_time)) FROM transcripts WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_one(&mut *conn)
        .await?;
    Ok(stored.max(transcript.unwrap_or(0.0)).round() as i64)
}

// ---- Reading ----------------------------------------------------------------------------------

/// The object as the local rows say it is now. `None`: there is nothing to say about it (it does not
/// exist here, or an outcome is still being written).
pub async fn read_local(conn: &mut SqliteConnection, addr: &Address) -> Result<Option<Local>, sqlx::Error> {
    let meeting = addr.meeting_id.as_deref().unwrap_or_default().to_string();
    let mut local = Local::default();
    match &addr.sub {
        Sub::Meeting => {
            let Some(row) = sqlx::query(
                "SELECT title, created_at, started_at, ended_at, platform, source, watch_id, origin_device_id,
                        calendar_event_id, calendar_source, calendar_attendees, processed_on, tag
                 FROM meetings WHERE id = ?",
            )
            .bind(&meeting)
            .fetch_optional(&mut *conn)
            .await?
            else {
                return Ok(None);
            };
            for col in ["title", "created_at", "started_at", "ended_at", "platform", "source", "watch_id", "calendar_event_id", "calendar_source", "calendar_attendees", "processed_on"] {
                local.fields.insert(col.to_string(), opt_str(&row, col)?);
            }
            // Where it was made: this device, if nothing says otherwise (set once, kept).
            let origin = match row.try_get::<Option<String>, _>("origin_device_id")? {
                Some(o) => o,
                None => {
                    let me = super::device_id(conn).await?;
                    sqlx::query("UPDATE meetings SET origin_device_id = ? WHERE id = ? AND origin_device_id IS NULL").bind(&me).bind(&meeting).execute(&mut *conn).await?;
                    me
                }
            };
            local.fields.insert("origin_device_id".into(), Value::String(origin));
            let tag = match row.try_get::<Option<String>, _>("tag")? {
                Some(name) => super::journal::ensure_tag_id(conn, &name).await?.map(Value::String).unwrap_or(Value::Null),
                None => Value::Null,
            };
            local.fields.insert("tag".into(), tag);
            local.fields.insert("duration_seconds".into(), json!(duration_seconds(conn, &meeting).await?));
        }
        Sub::Outcome => {
            let row: Option<(String, Option<String>)> = sqlx::query_as("SELECT status, result FROM summary_processes WHERE meeting_id = ?")
                .bind(&meeting)
                .fetch_optional(&mut *conn)
                .await?;
            match row {
                Some((status, Some(result))) if status.eq_ignore_ascii_case("completed") => {
                    local.fields.insert("result".into(), Value::String(result));
                }
                _ => return Ok(None),
            }
        }
        Sub::Ticks => {
            let rows: Vec<(String, String)> = sqlx::query_as("SELECT item_key, done_at FROM outcome_ticks WHERE meeting_id = ?")
                .bind(&meeting)
                .fetch_all(&mut *conn)
                .await?;
            if !meeting_exists(conn, &meeting).await? {
                return Ok(None);
            }
            local.elems = rows.into_iter().map(|(k, v)| (k, Value::String(v))).collect();
        }
        Sub::Markers => {
            let rows = sqlx::query("SELECT id, t, created_at FROM meeting_markers WHERE meeting_id = ? ORDER BY t, id").bind(&meeting).fetch_all(&mut *conn).await?;
            if rows.is_empty() {
                return Ok(None);
            }
            let mut items = Vec::new();
            for r in &rows {
                items.push(json!({ "id": r.try_get::<String, _>("id")?, "t": opt_f64(r, "t")?, "created_at": opt_str(r, "created_at")? }));
            }
            local.fields.insert("items".into(), Value::Array(items));
        }
        Sub::Gaps => {
            let rows = sqlx::query("SELECT id, t, duration, reason, created_at FROM meeting_gaps WHERE meeting_id = ? ORDER BY t, id").bind(&meeting).fetch_all(&mut *conn).await?;
            if rows.is_empty() {
                return Ok(None);
            }
            let mut items = Vec::new();
            for r in &rows {
                items.push(json!({ "id": r.try_get::<String, _>("id")?, "t": opt_f64(r, "t")?, "duration": opt_f64(r, "duration")?, "reason": opt_str(r, "reason")?, "created_at": opt_str(r, "created_at")? }));
            }
            local.fields.insert("items".into(), Value::Array(items));
        }
        Sub::Lines(chunk) => {
            // Only the generation this device is on exists here; another one is somebody's old copy.
            if addr.gen != super::generation::current(conn, &meeting).await? {
                return Ok(None);
            }
            let rows = sqlx::query(
                "SELECT id, transcript, timestamp, audio_start_time, audio_end_time, duration, speaker_id, confidence,
                        uncertain_word, uncertain_start, uncertain_end
                 FROM transcripts WHERE meeting_id = ?1
                 ORDER BY audio_start_time IS NULL, audio_start_time, rowid LIMIT ?2 OFFSET ?3",
            )
            .bind(&meeting)
            .bind(LINES_PER_CHUNK as i64)
            .bind((*chunk * LINES_PER_CHUNK) as i64)
            .fetch_all(&mut *conn)
            .await?;
            if rows.is_empty() && !(addr.gen.is_some() && *chunk == 0) {
                return Ok(None);
            }
            let mut lines = Vec::new();
            // A meeting has a handful of voices: look each one up once, not once per line.
            let mut names: std::collections::HashMap<Option<String>, Value> = std::collections::HashMap::new();
            for r in &rows {
                let sid = r.try_get::<Option<String>, _>("speaker_id")?;
                let speaker = match names.get(&sid) {
                    Some(v) => v.clone(),
                    None => {
                        let v = speaker_name(conn, sid.as_deref()).await?;
                        names.insert(sid, v.clone());
                        v
                    }
                };
                lines.push(json!({
                    "id": r.try_get::<String, _>("id")?,
                    "text": r.try_get::<String, _>("transcript")?,
                    "ts": r.try_get::<String, _>("timestamp")?,
                    "s": opt_f64(r, "audio_start_time")?,
                    "e": opt_f64(r, "audio_end_time")?,
                    "d": opt_f64(r, "duration")?,
                    "sp": speaker,
                    "c": opt_f64(r, "confidence")?,
                    "uw": opt_str(r, "uncertain_word")?,
                    "us": r.try_get::<Option<i64>, _>("uncertain_start")?,
                    "ue": r.try_get::<Option<i64>, _>("uncertain_end")?,
                }));
            }
            local.fields.insert("lines".into(), Value::Array(lines));
            if addr.gen.is_some() && *chunk == 0 {
                // How many chunks the generation has: a device that receives it waits for all of them.
                let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?").bind(&meeting).fetch_one(&mut *conn).await?;
                local.fields.insert("chunks".into(), json!(super::generation::chunks_for(total, addr.gen.as_ref())));
            }
        }
        Sub::Edits(line) => {
            let Some(row) = sqlx::query("SELECT text, speaker_id, created_at FROM transcript_edits WHERE meeting_id = ? AND line_id = ?")
                .bind(&meeting)
                .bind(line)
                .fetch_optional(&mut *conn)
                .await?
            else {
                return Ok(None);
            };
            local.fields.insert("text".into(), opt_str(&row, "text")?);
            let speaker = speaker_name(conn, row.try_get::<Option<String>, _>("speaker_id")?.as_deref()).await?;
            local.fields.insert("speaker".into(), speaker);
            local.fields.insert("created_at".into(), opt_str(&row, "created_at")?);
        }
        Sub::Typed(note) => {
            let Some(row) = sqlx::query("SELECT t, text, created_at FROM meeting_typed_notes WHERE id = ? AND meeting_id = ?")
                .bind(note)
                .bind(&meeting)
                .fetch_optional(&mut *conn)
                .await?
            else {
                return Ok(None);
            };
            local.fields.insert("t".into(), opt_f64(&row, "t")?);
            local.fields.insert("text".into(), opt_str(&row, "text")?);
            local.fields.insert("created_at".into(), opt_str(&row, "created_at")?);
            local.others = store::others_load(conn, note).await?;
        }
        Sub::Quote(quote) => {
            let Some(row) = sqlx::query("SELECT start_seconds, end_seconds, speaker_name, text, created_at FROM quotes WHERE id = ? AND meeting_id = ?")
                .bind(quote)
                .bind(&meeting)
                .fetch_optional(&mut *conn)
                .await?
            else {
                return Ok(None);
            };
            local.fields.insert("start_seconds".into(), opt_f64(&row, "start_seconds")?);
            local.fields.insert("end_seconds".into(), opt_f64(&row, "end_seconds")?);
            local.fields.insert("speaker_name".into(), opt_str(&row, "speaker_name")?);
            local.fields.insert("text".into(), opt_str(&row, "text")?);
            local.fields.insert("created_at".into(), opt_str(&row, "created_at")?);
        }
        Sub::Tag => {
            let Some(row) = sqlx::query("SELECT name, created_at FROM tags WHERE id = ?").bind(&addr.object_id).fetch_optional(&mut *conn).await? else {
                return Ok(None);
            };
            local.fields.insert("name".into(), opt_str(&row, "name")?);
            local.fields.insert("created_at".into(), opt_str(&row, "created_at")?);
        }
    }
    Ok(Some(local))
}

/// The ids of the lines in chunk `n` right now (for the chunk map).
pub async fn chunk_line_ids(conn: &mut SqliteConnection, meeting_id: &str, chunk: usize) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM transcripts WHERE meeting_id = ?1
         ORDER BY audio_start_time IS NULL, audio_start_time, rowid LIMIT ?2 OFFSET ?3",
    )
    .bind(meeting_id)
    .bind(LINES_PER_CHUNK as i64)
    .bind((chunk * LINES_PER_CHUNK) as i64)
    .fetch_all(conn)
    .await
}

pub async fn line_count(conn: &mut SqliteConnection, meeting_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?").bind(meeting_id).fetch_one(conn).await
}

/// How many chunks of lines the meeting has.
pub async fn chunk_count(conn: &mut SqliteConnection, meeting_id: &str) -> Result<usize, sqlx::Error> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?").bind(meeting_id).fetch_one(conn).await?;
    Ok((n.max(0) as usize).div_ceil(LINES_PER_CHUNK))
}

// ---- Writing ----------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Written {
    /// Applied. `unapplied` lists fields that could not be written here (a unique constraint); their
    /// base is left alone so they are not mistaken for a local change.
    Done { unapplied: Vec<String> },
    /// Cannot be applied yet (waiting for the meeting or a line, or an outcome is being written).
    Parked(String),
}

fn done() -> Result<Written, sqlx::Error> {
    Ok(Written::Done { unapplied: Vec::new() })
}

async fn resolve_tag_name(conn: &mut SqliteConnection, tag_id: &str) -> Result<String, sqlx::Error> {
    let id: String = sqlx::query_scalar("SELECT tag_id FROM sync_tag_alias WHERE alias_id = ?").bind(tag_id).fetch_optional(&mut *conn).await?.unwrap_or_else(|| tag_id.to_string());
    if let Some(name) = sqlx::query_scalar::<_, String>("SELECT name FROM tags WHERE id = ?").bind(&id).fetch_optional(&mut *conn).await? {
        return Ok(name);
    }
    // The tag object has not arrived (or was lost): a placeholder that the real tag's name replaces
    // when it does, so the meeting keeps its tag meanwhile.
    let name = format!("Tag {}", &id.trim_start_matches("tag-").chars().take(6).collect::<String>());
    sqlx::query("INSERT OR IGNORE INTO tags (name, created_at, id) VALUES (?, ?, ?)").bind(&name).bind(chrono::Utc::now()).bind(&id).execute(&mut *conn).await?;
    Ok(name)
}

/// Applies a merged document to the local rows. The caller has already decided that the document
/// should be applied (a held or evicted meeting never gets here).
pub async fn write_local(conn: &mut SqliteConnection, addr: &Address, doc: &Doc) -> Result<Written, sqlx::Error> {
    let meeting = addr.meeting_id.clone().unwrap_or_default();
    let now = chrono::Utc::now();
    match &addr.sub {
        Sub::Meeting => {
            let mut unapplied = Vec::new();
            let exists = meeting_exists(conn, &meeting).await?;
            let get = |n: &str| doc.field(n).and_then(Value::as_str).map(str::to_string);
            let title = get("title").unwrap_or_default();
            if !exists {
                let created = get("created_at").unwrap_or_else(|| now.to_rfc3339());
                // A watch id is unique on this device: if another meeting already has it, leave it out.
                let watch = get("watch_id");
                let watch_taken = match &watch {
                    Some(w) => sqlx::query_scalar::<_, i64>("SELECT 1 FROM meetings WHERE watch_id = ?").bind(w).fetch_optional(&mut *conn).await?.is_some(),
                    None => false,
                };
                if watch_taken {
                    unapplied.push("watch_id".to_string());
                }
                // No audio here; nothing to diarize, send or announce for a meeting made elsewhere.
                sqlx::query(
                    "INSERT INTO meetings (id, title, created_at, updated_at, started_at, ended_at, platform, source, watch_id,
                        origin_device_id, calendar_event_id, calendar_source, calendar_attendees, processed_on,
                        diarization_status, outcome_notified_at, transcription_webhook_dispatched_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'completed', ?, ?)",
                )
                .bind(&meeting)
                .bind(&title)
                .bind(created)
                .bind(now)
                .bind(get("started_at"))
                .bind(get("ended_at"))
                .bind(get("platform"))
                .bind(get("source").unwrap_or_else(|| "recording".into()))
                .bind(if watch_taken { None } else { watch })
                .bind(get("origin_device_id"))
                .bind(get("calendar_event_id"))
                .bind(get("calendar_source"))
                .bind(get("calendar_attendees"))
                .bind(get("processed_on"))
                .bind(now.to_rfc3339())
                .bind(now.to_rfc3339())
                .execute(&mut *conn)
                .await?;
            } else {
                for (col, name) in [
                    ("title", "title"),
                    ("created_at", "created_at"),
                    ("started_at", "started_at"),
                    ("ended_at", "ended_at"),
                    ("platform", "platform"),
                    ("source", "source"),
                    ("origin_device_id", "origin_device_id"),
                    ("calendar_event_id", "calendar_event_id"),
                    ("calendar_source", "calendar_source"),
                    ("calendar_attendees", "calendar_attendees"),
                    ("processed_on", "processed_on"),
                ] {
                    let Some(field) = doc.fields.get(name) else { continue };
                    let value = field.v.as_str().map(str::to_string);
                    if (col == "title" || col == "source" || col == "created_at") && value.is_none() {
                        continue; // NOT NULL
                    }
                    let sql = format!("UPDATE meetings SET {col} = ?1, updated_at = ?3 WHERE id = ?2 AND {col} IS NOT ?1");
                    sqlx::query(&sql).bind(value).bind(&meeting).bind(now).execute(&mut *conn).await?;
                }
                if let Some(field) = doc.fields.get("watch_id") {
                    let r = sqlx::query("UPDATE meetings SET watch_id = ?1 WHERE id = ?2 AND watch_id IS NOT ?1").bind(field.v.as_str()).bind(&meeting).execute(&mut *conn).await;
                    if r.is_err() {
                        unapplied.push("watch_id".to_string());
                    }
                }
                sqlx::query("UPDATE transcript_chunks SET meeting_name = ? WHERE meeting_id = ?").bind(&title).bind(&meeting).execute(&mut *conn).await?;
            }
            if let Some(field) = doc.fields.get("tag") {
                let name = match field.v.as_str() {
                    Some(id) => Some(resolve_tag_name(conn, id).await?),
                    None => None,
                };
                sqlx::query("UPDATE meetings SET tag = ?1 WHERE id = ?2 AND tag IS NOT ?1").bind(name).bind(&meeting).execute(&mut *conn).await?;
            }
            if let Some(d) = doc.field("duration_seconds").and_then(Value::as_f64) {
                let state = store::meeting_state(conn, &meeting).await?.unwrap_or_else(|| store::STATE_SYNCED.to_string());
                store::set_meeting_state(conn, &meeting, &state, Some(d)).await?;
            }
            Ok(Written::Done { unapplied })
        }
        Sub::Outcome => {
            let Some(result) = doc.str_field("result") else { return done() };
            if !meeting_exists(conn, &meeting).await? {
                return Ok(Written::Parked("waiting for the meeting".into()));
            }
            let status: Option<String> = sqlx::query_scalar("SELECT status FROM summary_processes WHERE meeting_id = ?").bind(&meeting).fetch_optional(&mut *conn).await?;
            if status.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("pending")) {
                return Ok(Written::Parked("an outcome is being written here".into()));
            }
            // What was here before stays as the undo copy when it is different.
            sqlx::query(
                "INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES (?1, 'completed', ?2, ?2, ?3)
                 ON CONFLICT(meeting_id) DO UPDATE SET
                    result_backup = CASE WHEN result IS NOT NULL AND result != excluded.result THEN result ELSE result_backup END,
                    result_backup_timestamp = CASE WHEN result IS NOT NULL AND result != excluded.result THEN excluded.updated_at ELSE result_backup_timestamp END,
                    result = excluded.result, status = 'completed', error = NULL, updated_at = excluded.updated_at",
            )
            .bind(&meeting)
            .bind(now)
            .bind(result)
            .execute(&mut *conn)
            .await?;
            done()
        }
        Sub::Ticks => {
            if !meeting_exists(conn, &meeting).await? {
                return Ok(Written::Parked("waiting for the meeting".into()));
            }
            for (key, e) in &doc.elems {
                if e.live() {
                    let done_at = e.v.as_str().map(str::to_string).unwrap_or_else(|| now.to_rfc3339());
                    sqlx::query("INSERT INTO outcome_ticks (meeting_id, item_key, done_at) VALUES (?, ?, ?) ON CONFLICT(meeting_id, item_key) DO UPDATE SET done_at = excluded.done_at")
                        .bind(&meeting)
                        .bind(key)
                        .bind(done_at)
                        .execute(&mut *conn)
                        .await?;
                } else {
                    sqlx::query("DELETE FROM outcome_ticks WHERE meeting_id = ? AND item_key = ?").bind(&meeting).bind(key).execute(&mut *conn).await?;
                }
            }
            done()
        }
        Sub::Markers | Sub::Gaps => {
            if !meeting_exists(conn, &meeting).await? {
                return Ok(Written::Parked("waiting for the meeting".into()));
            }
            let items = doc.field("items").and_then(Value::as_array).cloned().unwrap_or_default();
            let table = if addr.sub == Sub::Markers { "meeting_markers" } else { "meeting_gaps" };
            sqlx::query(&format!("DELETE FROM {table} WHERE meeting_id = ?")).bind(&meeting).execute(&mut *conn).await?;
            for item in items {
                let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                let created = item.get("created_at").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| now.to_rfc3339());
                let t = item.get("t").and_then(Value::as_f64).unwrap_or(0.0);
                if addr.sub == Sub::Markers {
                    sqlx::query("INSERT OR REPLACE INTO meeting_markers (id, meeting_id, t, created_at) VALUES (?, ?, ?, ?)").bind(id).bind(&meeting).bind(t).bind(created).execute(&mut *conn).await?;
                } else {
                    let duration = item.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
                    let reason = item.get("reason").and_then(Value::as_str).unwrap_or("").to_string();
                    sqlx::query("INSERT OR REPLACE INTO meeting_gaps (id, meeting_id, t, duration, reason, created_at) VALUES (?, ?, ?, ?, ?, ?)")
                        .bind(id)
                        .bind(&meeting)
                        .bind(t)
                        .bind(duration)
                        .bind(reason)
                        .bind(created)
                        .execute(&mut *conn)
                        .await?;
                }
            }
            done()
        }
        Sub::Lines(chunk) => {
            if !meeting_exists(conn, &meeting).await? {
                return Ok(Written::Parked("waiting for the meeting".into()));
            }
            if addr.gen != super::generation::current(conn, &meeting).await? {
                return done(); // a generation this device is not on: the caller decides what to do with it
            }
            let lines = doc.field("lines").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut new_ids = Vec::new();
            let mut speakers: std::collections::HashMap<String, String> = std::collections::HashMap::new();
            for l in &lines {
                let id = l.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                if id.is_empty() {
                    continue;
                }
                let speaker = match l.get("sp").and_then(Value::as_str) {
                    Some(name) if !name.trim().is_empty() => match speakers.get(name) {
                        Some(id) => Some(id.clone()),
                        None => {
                            let id = speaker_for_name(conn, &meeting, name).await?;
                            speakers.insert(name.to_string(), id.clone());
                            Some(id)
                        }
                    },
                    _ => None,
                };
                sqlx::query(
                    "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration,
                        speaker_id, confidence, uncertain_word, uncertain_start, uncertain_end)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                     ON CONFLICT(id) DO UPDATE SET transcript = excluded.transcript, timestamp = excluded.timestamp,
                        audio_start_time = excluded.audio_start_time, audio_end_time = excluded.audio_end_time,
                        duration = excluded.duration, speaker_id = excluded.speaker_id, confidence = excluded.confidence,
                        uncertain_word = excluded.uncertain_word, uncertain_start = excluded.uncertain_start,
                        uncertain_end = excluded.uncertain_end
                     WHERE transcripts.meeting_id = excluded.meeting_id",
                )
                .bind(&id)
                .bind(&meeting)
                .bind(l.get("text").and_then(Value::as_str).unwrap_or(""))
                .bind(l.get("ts").and_then(Value::as_str).unwrap_or("00:00"))
                .bind(l.get("s").and_then(Value::as_f64))
                .bind(l.get("e").and_then(Value::as_f64))
                .bind(l.get("d").and_then(Value::as_f64))
                .bind(speaker)
                .bind(l.get("c").and_then(Value::as_f64))
                .bind(l.get("uw").and_then(Value::as_str))
                .bind(l.get("us").and_then(Value::as_i64))
                .bind(l.get("ue").and_then(Value::as_i64))
                .execute(&mut *conn)
                .await?;
                new_ids.push(id);
            }
            // The lines this chunk replaced and no longer has go, unless the person corrected them.
            let old: Vec<String> = sqlx::query_scalar("SELECT line_id FROM sync_chunk_lines WHERE meeting_id = ? AND chunk = ?").bind(&meeting).bind(*chunk as i64).fetch_all(&mut *conn).await?;
            let kept: std::collections::HashSet<&String> = new_ids.iter().collect();
            for id in old.into_iter().filter(|id| !kept.contains(id)) {
                remove_line_unless_corrected(conn, &meeting, &id).await?;
            }
            store::chunk_lines_replace(conn, &meeting, *chunk, &new_ids).await?;
            done()
        }
        Sub::Edits(line) => {
            if !meeting_exists(conn, &meeting).await? {
                return Ok(Written::Parked("waiting for the meeting".into()));
            }
            let line_here = sqlx::query_scalar::<_, i64>("SELECT 1 FROM transcripts WHERE id = ? AND meeting_id = ?").bind(line).bind(&meeting).fetch_optional(&mut *conn).await?.is_some();
            if !line_here {
                return Ok(Written::Parked("waiting for the line".into()));
            }
            let text = as_opt_str(doc.field("text"));
            let speaker = match doc.str_field("speaker") {
                Some(name) if !name.trim().is_empty() => Some(speaker_for_name(conn, &meeting, name).await?),
                _ => None,
            };
            if text.is_none() && speaker.is_none() {
                sqlx::query("DELETE FROM transcript_edits WHERE meeting_id = ? AND line_id = ?").bind(&meeting).bind(line).execute(&mut *conn).await?;
                return done();
            }
            let created = as_opt_str(doc.field("created_at")).unwrap_or_else(|| now.to_rfc3339());
            sqlx::query(
                "INSERT INTO transcript_edits (meeting_id, line_id, text, speaker_id, created_at) VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(meeting_id, line_id) DO UPDATE SET text = excluded.text, speaker_id = excluded.speaker_id",
            )
            .bind(&meeting)
            .bind(line)
            .bind(text)
            .bind(speaker)
            .bind(created)
            .execute(&mut *conn)
            .await?;
            done()
        }
        Sub::Typed(note) => {
            if !meeting_exists(conn, &meeting).await? {
                return Ok(Written::Parked("waiting for the meeting".into()));
            }
            let text = doc.str_field("text").unwrap_or("");
            let t = doc.field("t").and_then(Value::as_f64).unwrap_or(-1.0);
            let created = as_opt_str(doc.field("created_at")).unwrap_or_else(|| now.to_rfc3339());
            sqlx::query(
                "INSERT INTO meeting_typed_notes (id, meeting_id, t, text, created_at) VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(id) DO UPDATE SET t = excluded.t, text = excluded.text WHERE meeting_typed_notes.meeting_id = excluded.meeting_id",
            )
            .bind(note)
            .bind(&meeting)
            .bind(t)
            .bind(text)
            .bind(created)
            .execute(&mut *conn)
            .await?;
            store::others_store(conn, note, &meeting, &doc.others).await?;
            done()
        }
        Sub::Quote(quote) => {
            if !meeting_exists(conn, &meeting).await? {
                return Ok(Written::Parked("waiting for the meeting".into()));
            }
            let created = as_opt_str(doc.field("created_at")).unwrap_or_else(|| now.to_rfc3339());
            sqlx::query(
                "INSERT INTO quotes (id, meeting_id, line_id, start_seconds, end_seconds, speaker_name, text, created_at)
                 VALUES (?, ?, NULL, ?, ?, ?, ?, ?)
                 ON CONFLICT(id) DO UPDATE SET start_seconds = excluded.start_seconds, end_seconds = excluded.end_seconds,
                    speaker_name = excluded.speaker_name, text = excluded.text WHERE quotes.meeting_id = excluded.meeting_id",
            )
            .bind(quote)
            .bind(&meeting)
            .bind(doc.field("start_seconds").and_then(Value::as_f64).unwrap_or(0.0))
            .bind(doc.field("end_seconds").and_then(Value::as_f64).unwrap_or(0.0))
            .bind(as_opt_str(doc.field("speaker_name")))
            .bind(doc.str_field("text").unwrap_or(""))
            .bind(created)
            .execute(&mut *conn)
            .await?;
            done()
        }
        Sub::Tag => write_tag(conn, &addr.object_id, doc).await,
    }
}

async fn remove_line_unless_corrected(conn: &mut SqliteConnection, meeting: &str, line_id: &str) -> Result<(), sqlx::Error> {
    let corrected = sqlx::query_scalar::<_, i64>("SELECT 1 FROM transcript_edits WHERE meeting_id = ? AND line_id = ?").bind(meeting).bind(line_id).fetch_optional(&mut *conn).await?.is_some();
    if !corrected {
        sqlx::query("DELETE FROM transcripts WHERE id = ? AND meeting_id = ?").bind(line_id).bind(meeting).execute(&mut *conn).await?;
    }
    Ok(())
}

/// A tag arriving as an object. Two devices that independently made the same tag have two ids; the
/// lower id wins (OPEN S1) and the other becomes an alias, so nothing refers to a tag that is gone.
async fn write_tag(conn: &mut SqliteConnection, tag_id: &str, doc: &Doc) -> Result<Written, sqlx::Error> {
    let Some(name) = doc.str_field("name").map(str::trim).filter(|n| !n.is_empty()) else { return done() };
    let created = as_opt_str(doc.field("created_at")).unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
    let by_id: Option<String> = sqlx::query_scalar("SELECT name FROM tags WHERE id = ?").bind(tag_id).fetch_optional(&mut *conn).await?;
    if let Some(current) = by_id {
        if current != name {
            let r = sqlx::query("UPDATE tags SET name = ? WHERE id = ?").bind(name).bind(tag_id).execute(&mut *conn).await;
            if r.is_err() {
                return Ok(Written::Done { unapplied: vec!["name".into()] });
            }
        }
        return done();
    }
    let by_name: Option<(Option<String>,)> = sqlx::query_as("SELECT id FROM tags WHERE name = ?").bind(name).fetch_optional(&mut *conn).await?;
    match by_name {
        None => {
            sqlx::query("INSERT INTO tags (name, created_at, id) VALUES (?, ?, ?)").bind(name).bind(created).bind(tag_id).execute(&mut *conn).await?;
        }
        Some((None,)) => {
            sqlx::query("UPDATE tags SET id = ? WHERE name = ? AND id IS NULL").bind(tag_id).bind(name).execute(&mut *conn).await?;
        }
        Some((Some(local),)) => {
            let (keep, alias) = if tag_id < local.as_str() { (tag_id.to_string(), local.clone()) } else { (local.clone(), tag_id.to_string()) };
            if keep != local {
                sqlx::query("UPDATE tags SET id = ? WHERE id = ?").bind(&keep).bind(&local).execute(&mut *conn).await?;
            }
            sqlx::query("INSERT OR REPLACE INTO sync_tag_alias (alias_id, tag_id) VALUES (?, ?)").bind(&alias).bind(&keep).execute(&mut *conn).await?;
        }
    }
    done()
}

/// A tombstone for a part of a meeting: the rows are removed here.
pub async fn delete_local(conn: &mut SqliteConnection, addr: &Address) -> Result<(), sqlx::Error> {
    let meeting = addr.meeting_id.clone().unwrap_or_default();
    match &addr.sub {
        Sub::Meeting => {} // purge_meeting
        Sub::Outcome => {
            sqlx::query("DELETE FROM summary_processes WHERE meeting_id = ?").bind(&meeting).execute(&mut *conn).await?;
        }
        Sub::Ticks => {
            sqlx::query("DELETE FROM outcome_ticks WHERE meeting_id = ?").bind(&meeting).execute(&mut *conn).await?;
        }
        Sub::Markers => {
            sqlx::query("DELETE FROM meeting_markers WHERE meeting_id = ?").bind(&meeting).execute(&mut *conn).await?;
        }
        Sub::Gaps => {
            sqlx::query("DELETE FROM meeting_gaps WHERE meeting_id = ?").bind(&meeting).execute(&mut *conn).await?;
        }
        Sub::Lines(chunk) => {
            if addr.gen != super::generation::current(conn, &meeting).await? {
                return Ok(()); // a chunk of another generation: its lines are not here
            }
            let old: Vec<String> = sqlx::query_scalar("SELECT line_id FROM sync_chunk_lines WHERE meeting_id = ? AND chunk = ?").bind(&meeting).bind(*chunk as i64).fetch_all(&mut *conn).await?;
            for id in old {
                remove_line_unless_corrected(conn, &meeting, &id).await?;
            }
            sqlx::query("DELETE FROM sync_chunk_lines WHERE meeting_id = ? AND chunk = ?").bind(&meeting).bind(*chunk as i64).execute(&mut *conn).await?;
        }
        Sub::Edits(line) => {
            sqlx::query("DELETE FROM transcript_edits WHERE meeting_id = ? AND line_id = ?").bind(&meeting).bind(line).execute(&mut *conn).await?;
        }
        Sub::Typed(note) => {
            sqlx::query("DELETE FROM meeting_typed_notes WHERE id = ? AND meeting_id = ?").bind(note).bind(&meeting).execute(&mut *conn).await?;
            sqlx::query("DELETE FROM sync_other_versions WHERE note_id = ?").bind(note).execute(&mut *conn).await?;
        }
        Sub::Quote(quote) => {
            sqlx::query("DELETE FROM quotes WHERE id = ? AND meeting_id = ?").bind(quote).bind(&meeting).execute(&mut *conn).await?;
        }
        Sub::Tag => {
            sqlx::query("DELETE FROM tags WHERE id = ?").bind(&addr.object_id).execute(&mut *conn).await?;
        }
    }
    Ok(())
}

/// Removes a meeting from this device on a remote delete: every row, without journaling (the delete
/// came from the service; sending it back would be an echo). Returns the folder to remove, if any.
pub async fn purge_meeting(conn: &mut SqliteConnection, meeting_id: &str) -> Result<Option<String>, sqlx::Error> {
    let folder: Option<Option<String>> = sqlx::query_scalar("SELECT folder_path FROM meetings WHERE id = ?").bind(meeting_id).fetch_optional(&mut *conn).await?;
    for table in ["transcript_chunks", "outcome_ticks", "summary_processes", "transcripts", "webhook_deliveries"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE meeting_id = ?")).bind(meeting_id).execute(&mut *conn).await?;
    }
    sqlx::query("DELETE FROM meetings WHERE id = ?").bind(meeting_id).execute(&mut *conn).await?;
    store::forget_meeting(conn, meeting_id, true).await?;
    Ok(folder.flatten())
}

/// Every object a meeting could be addressed by right now (used to restore a whole meeting).
pub fn meeting_object_ids(meeting_id: &str) -> Vec<(ObjectKind, String)> {
    vec![
        (ObjectKind::Meeting, ids::meeting(meeting_id)),
        (ObjectKind::Outcome, ids::outcome(meeting_id)),
        (ObjectKind::Ticks, ids::ticks(meeting_id)),
    ]
}

/// A map of the `others` for a note, for the caller that wants to show "another version".
pub async fn other_versions(conn: &mut SqliteConnection, note_id: &str) -> Result<BTreeMap<Hlc, String>, sqlx::Error> {
    Ok(store::others_load(conn, note_id).await?.into_iter().filter_map(|(h, v)| Some((h, v.as_str()?.to_string()))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_parse_the_ids_the_journal_writes() {
        let a = Address::parse("lines", "meeting-1/lines/3").unwrap();
        assert_eq!((a.meeting_id.as_deref(), a.sub), (Some("meeting-1"), Sub::Lines(3)));
        let a = Address::parse("edits", "meeting-1/edits/transcript-9").unwrap();
        assert_eq!(a.sub, Sub::Edits("transcript-9".into()));
        assert_eq!(Address::parse("quotes", "m/quote/q").unwrap().sub, Sub::Quote("q".into()));
        assert_eq!(Address::parse("typed", "m/typed/n").unwrap().sub, Sub::Typed("n".into()));
        assert_eq!(Address::parse("tag", "tag-abc").unwrap().meeting_id, None);
        assert!(Address::parse("meeting", "m1").unwrap().is_meeting());
        // Unknown kinds, the legacy notes table and malformed ids are not addresses.
        assert!(Address::parse("speakers", "x").is_none());
        assert!(Address::parse("notes", "m1/notes").is_none());
        assert!(Address::parse("lines", "m1/lines/x").is_none());
        assert!(Address::parse("outcome", "m1/ticks").is_none());
        assert!(Address::parse("tag", "sales").is_none());
        assert!(Address::parse("meeting", "a/b").is_none());
    }

    #[test]
    fn only_ids_the_service_accepts_are_synced() {
        assert!(id_is_syncable("meeting-0b9d/edits/transcript-1"));
        assert!(!id_is_syncable(""));
        assert!(!id_is_syncable("has space"));
        assert!(!id_is_syncable(&"x".repeat(129)));
    }

    #[test]
    fn generic_speaker_labels_are_recognised() {
        assert!(is_generic_label("Speaker 2"));
        assert!(!is_generic_label("Speaker"));
        assert!(!is_generic_label("Speaker Bo"));
        assert!(!is_generic_label("Maja"));
    }
}
