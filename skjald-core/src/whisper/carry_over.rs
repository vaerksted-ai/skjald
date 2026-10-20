//! What survives "transcribe again".
//!
//! A full re-transcription replaces every `transcripts` row with new ones, and new line ids.
//! Everything that pointed at an old id would be lost: `transcript_edits` rows cascade away with
//! their line, `quotes.line_id` is set to NULL, and the per-line `speaker_id` is gone with the row.
//! [`snapshot`] reads those before the old rows are deleted and [`restore`] puts them back on the
//! new rows, in the same transaction, by this rule.
//!
//! **Matching.** An old line is paired with at most one new line (and a new line with at most one
//! old one). A pair needs overlapping time: the overlap must cover at least half of the shorter of
//! the two lines. Among candidates the one with equal words wins, then the larger share, then the
//! larger overlap.
//!
//! **Corrections** (`transcript_edits`) are tied to what the engine wrote, because the person
//! corrected those words:
//! * the correction's text is kept only if the new line's engine text is the same as the old
//!   line's (ignoring case, punctuation and spacing);
//! * a speaker reassignment belongs to the voice at that time, not to the words, so it is kept on
//!   any matched line;
//! * anything not kept is **never deleted**: the whole edit is parked in
//!   `transcript_edits_detached` with the old words, the time, and a reason (`text_changed` or
//!   `no_match`), readable through [`detached_edits`].
//!
//! **Speaker assignments** (`transcripts.speaker_id`) move to the matched new line.
//! **Quotes** snapshot their text, so they read the same either way; their `line_id` is pointed
//! at the matched new line, or stays NULL.

use serde::Serialize;
use sqlx::SqliteConnection;
use sqlx::SqlitePool;
use std::collections::HashMap;

/// Share of the shorter line the overlap has to cover.
const MIN_OVERLAP_SHARE: f64 = 0.5;

#[derive(Debug, Clone)]
pub struct OldEdit {
    pub text: Option<String>,
    pub speaker_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct OldLine {
    pub id: String,
    pub text: String,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub speaker_id: Option<String>,
    pub edit: Option<OldEdit>,
}

#[derive(Debug, Clone)]
pub struct NewLine {
    pub id: String,
    pub text: String,
    pub start: f64,
    pub end: f64,
}

/// Everything read before the old transcript is deleted.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub lines: Vec<OldLine>,
    /// `(quote id, old line id)` for quotes that point at a line.
    pub quotes: Vec<(String, String)>,
}

/// A correction that could not follow its line to a new transcript.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DetachedEdit {
    pub old_line_id: String,
    pub original_text: String,
    pub line_start: Option<f64>,
    pub line_end: Option<f64>,
    pub text: Option<String>,
    pub speaker_id: Option<String>,
    pub reason: String,
    pub edit_created_at: String,
    pub detached_at: String,
}

fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Pairs old lines with new lines (see the module docs). Returns `old index -> new index`.
pub fn match_lines(old: &[OldLine], new: &[NewLine]) -> HashMap<usize, usize> {
    // (words equal, share, overlap, old index, new index)
    let mut pairs: Vec<(bool, f64, f64, usize, usize)> = Vec::new();
    let new_norm: Vec<String> = new.iter().map(|n| normalize(&n.text)).collect();
    for (i, o) in old.iter().enumerate() {
        let (Some(os), Some(oe)) = (o.start, o.end) else { continue };
        let on = normalize(&o.text);
        for (j, n) in new.iter().enumerate() {
            let overlap = oe.min(n.end) - os.max(n.start);
            if overlap <= 0.0 {
                continue;
            }
            let shorter = (oe - os).min(n.end - n.start).max(0.01);
            let share = overlap / shorter;
            if share >= MIN_OVERLAP_SHARE {
                pairs.push((on == new_norm[j], share, overlap, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
            .then(b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.3.cmp(&b.3))
            .then(a.4.cmp(&b.4))
    });
    let mut matched = HashMap::new();
    let mut taken = std::collections::HashSet::new();
    for (_, _, _, i, j) in pairs {
        if matched.contains_key(&i) || taken.contains(&j) {
            continue;
        }
        matched.insert(i, j);
        taken.insert(j);
    }
    matched
}

/// Reads the old lines, their corrections and the quotes that point at them. Call before the old
/// rows are deleted.
pub async fn snapshot(conn: &mut SqliteConnection, meeting_id: &str) -> Result<Snapshot, sqlx::Error> {
    type Row = (String, String, Option<f64>, Option<f64>, Option<String>, Option<String>, Option<String>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT t.id, t.transcript, t.audio_start_time, t.audio_end_time, t.speaker_id,
                e.text, e.speaker_id, e.created_at
         FROM transcripts t
         LEFT JOIN transcript_edits e ON e.line_id = t.id AND e.meeting_id = t.meeting_id
         WHERE t.meeting_id = ? ORDER BY t.audio_start_time, t.timestamp",
    )
    .bind(meeting_id)
    .fetch_all(&mut *conn)
    .await?;
    let lines = rows
        .into_iter()
        .map(|(id, text, start, end, speaker_id, etext, espeaker, ecreated)| OldLine {
            id,
            text,
            start,
            end,
            speaker_id,
            edit: ecreated.map(|created_at| OldEdit { text: etext, speaker_id: espeaker, created_at }),
        })
        .collect();
    let quotes: Vec<(String, String)> =
        sqlx::query_as("SELECT id, line_id FROM quotes WHERE meeting_id = ? AND line_id IS NOT NULL")
            .bind(meeting_id)
            .fetch_all(&mut *conn)
            .await?;
    Ok(Snapshot { lines, quotes })
}

/// What [`restore_into`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Restored {
    /// Corrections parked in `transcript_edits_detached`.
    pub detached: usize,
    /// New line ids that now carry a correction this call wrote (sync journals exactly these).
    pub carried: Vec<String>,
}

/// Puts corrections, speaker assignments and quote links onto the new rows (already inserted),
/// and parks what cannot follow. Returns how many corrections were detached.
pub async fn restore(
    conn: &mut SqliteConnection,
    meeting_id: &str,
    snap: &Snapshot,
    new: &[NewLine],
) -> Result<usize, sqlx::Error> {
    Ok(restore_into(conn, meeting_id, snap, new, false).await?.detached)
}

/// [`restore`] with a choice about a new line that already has a correction. `keep_existing` is for a
/// device that received a re-transcription made elsewhere (docs/SYNC_DESIGN.md 3.1): a correction that
/// arrived with the new lines is somebody's later word and stays; the one carried from the old lines
/// is parked instead of overwriting it (when they say the same thing nothing is parked).
pub async fn restore_into(
    conn: &mut SqliteConnection,
    meeting_id: &str,
    snap: &Snapshot,
    new: &[NewLine],
    keep_existing: bool,
) -> Result<Restored, sqlx::Error> {
    let matched = match_lines(&snap.lines, new);
    let now = chrono::Utc::now().to_rfc3339();
    let mut out = Restored::default();

    for (i, old) in snap.lines.iter().enumerate() {
        let target = matched.get(&i).map(|j| &new[*j]);

        if let (Some(n), Some(speaker)) = (target, &old.speaker_id) {
            sqlx::query("UPDATE transcripts SET speaker_id = ? WHERE id = ? AND speaker_id IS NULL")
                .bind(speaker)
                .bind(&n.id)
                .execute(&mut *conn)
                .await?;
        }

        let Some(edit) = &old.edit else { continue };
        let same_words = target.is_some_and(|n| normalize(&n.text) == normalize(&old.text));
        let (keep_text, keep_speaker) = match target {
            None => (None, None),
            Some(_) if same_words => (edit.text.clone(), edit.speaker_id.clone()),
            Some(_) => (None, edit.speaker_id.clone()),
        };
        // A speaker part that equals the voice the new line already has is no correction.
        let keep_speaker = keep_speaker.filter(|s| old.speaker_id.as_deref() != Some(s.as_str()));
        let mut park_reason: Option<&str> = None;

        if let Some(n) = target {
            if keep_text.is_some() || keep_speaker.is_some() {
                let existing: Option<(Option<String>, Option<String>)> = if keep_existing {
                    sqlx::query_as("SELECT text, speaker_id FROM transcript_edits WHERE meeting_id = ? AND line_id = ?")
                        .bind(meeting_id)
                        .bind(&n.id)
                        .fetch_optional(&mut *conn)
                        .await?
                } else {
                    None
                };
                match existing {
                    Some(e) if e == (keep_text.clone(), keep_speaker.clone()) => {} // the same correction is already there
                    Some(_) => park_reason = Some("edited_elsewhere"),
                    None => {
                        sqlx::query(
                            "INSERT OR REPLACE INTO transcript_edits (meeting_id, line_id, text, speaker_id, created_at)
                             VALUES (?, ?, ?, ?, ?)",
                        )
                        .bind(meeting_id)
                        .bind(&n.id)
                        .bind(&keep_text)
                        .bind(&keep_speaker)
                        .bind(&edit.created_at)
                        .execute(&mut *conn)
                        .await?;
                        out.carried.push(n.id.clone());
                    }
                }
            }
        }

        // Anything of the correction's text that was not kept is parked, whole.
        let reason = match park_reason {
            Some(r) => Some(r),
            None if edit.text.is_some() && keep_text.is_none() || target.is_none() => Some(if target.is_none() { "no_match" } else { "text_changed" }),
            None => None,
        };
        if let Some(reason) = reason {
            sqlx::query(
                "INSERT OR REPLACE INTO transcript_edits_detached
                    (meeting_id, old_line_id, original_text, line_start, line_end, line_speaker_id, text,
                     speaker_id, edit_created_at, reason, detached_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(meeting_id)
            .bind(&old.id)
            .bind(&old.text)
            .bind(old.start)
            .bind(old.end)
            .bind(&old.speaker_id)
            .bind(&edit.text)
            .bind(&edit.speaker_id)
            .bind(&edit.created_at)
            .bind(reason)
            .bind(&now)
            .execute(&mut *conn)
            .await?;
            out.detached += 1;
        }
    }

    let by_old: HashMap<&str, usize> = snap.lines.iter().enumerate().map(|(i, l)| (l.id.as_str(), i)).collect();
    for (quote_id, old_line) in &snap.quotes {
        let Some(n) = by_old.get(old_line.as_str()).and_then(|i| matched.get(i)).map(|j| &new[*j]) else { continue };
        sqlx::query("UPDATE quotes SET line_id = ? WHERE id = ?").bind(&n.id).bind(quote_id).execute(&mut *conn).await?;
    }
    Ok(out)
}

// ---- Replacing a transcript -------------------------------------------------------------------

/// One line of a new transcript.
#[derive(Debug, Clone)]
pub struct Row {
    pub id: String,
    pub text: String,
    pub timestamp: String,
    pub start: f64,
    pub end: f64,
    pub confidence: Option<f32>,
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
}

pub async fn insert_rows(tx: &mut SqliteConnection, meeting_id: &str, rows: &[Row]) -> Result<(), String> {
    for r in rows {
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration,
                                      confidence, uncertain_word, uncertain_start, uncertain_end)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&r.id)
        .bind(meeting_id)
        .bind(&r.text)
        .bind(&r.timestamp)
        .bind(r.start)
        .bind(r.end)
        .bind(r.end - r.start)
        .bind(r.confidence)
        .bind(&r.uncertain_word)
        .bind(r.uncertain_start)
        .bind(r.uncertain_end)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("Failed to insert transcript: {e}"))?;
    }
    Ok(())
}

/// Replaces every line of the session with `rows` in one transaction (so a failure keeps the old
/// transcript) and marks the whole recording as covered. This is `whisper::rest::replace_lines` without
/// the engine types, so it compiles (and is tested) without whisper.
///
/// New line ids would orphan corrections, speaker assignments and quote links: they are read first and
/// what still fits moves onto the new lines ([`restore`]); the rest is parked, never dropped. **With sync
/// on, the same transaction tells the sync engine** ([`crate::sync::generation::after_replace`]): the
/// replaced chunks and corrections are tombstoned, the new ones queued, and the transcript gets a new
/// generation. With sync off that is one `SELECT` and nothing else.
pub async fn replace_transcript(pool: &SqlitePool, meeting_id: &str, audio_duration: f64, rows: &[Row]) -> Result<usize, String> {
    let mut tx = pool.begin().await.map_err(|e| format!("Failed to start transaction: {e}"))?;
    let snapshot = snapshot(&mut tx, meeting_id).await.map_err(|e| format!("Failed to read the corrections: {e}"))?;
    sqlx::query("DELETE FROM transcripts WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("Failed to delete existing transcripts: {e}"))?;
    insert_rows(&mut tx, meeting_id, rows).await?;
    let new_lines: Vec<NewLine> = rows.iter().map(|r| NewLine { id: r.id.clone(), text: r.text.clone(), start: r.start, end: r.end }).collect();
    restore(&mut tx, meeting_id, &snapshot, &new_lines).await.map_err(|e| format!("Failed to keep the corrections: {e}"))?;
    sqlx::query("UPDATE meetings SET transcription_error = NULL, transcription_covered_until = ? WHERE id = ?")
        .bind(audio_duration)
        .bind(meeting_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("Failed to record the coverage: {e}"))?;
    let old_ids: Vec<String> = snapshot.lines.iter().map(|l| l.id.clone()).collect();
    crate::sync::generation::after_replace(&mut tx, meeting_id, &old_ids).await.map_err(|e| format!("Failed to queue the new transcript for sync: {e}"))?;
    tx.commit().await.map_err(|e| format!("Failed to commit transaction: {e}"))?;
    Ok(rows.len())
}

/// The corrections of a session that a re-transcription could not move, oldest first.
pub async fn detached_edits(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<DetachedEdit>, sqlx::Error> {
    type Row = (String, String, Option<f64>, Option<f64>, Option<String>, Option<String>, String, String, String);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT old_line_id, original_text, line_start, line_end, text, speaker_id, reason, edit_created_at, detached_at
         FROM transcript_edits_detached WHERE meeting_id = ? ORDER BY line_start, old_line_id",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(old_line_id, original_text, line_start, line_end, text, speaker_id, reason, edit_created_at, detached_at)| {
            DetachedEdit { old_line_id, original_text, line_start, line_end, text, speaker_id, reason, edit_created_at, detached_at }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old(id: &str, text: &str, s: f64, e: f64) -> OldLine {
        OldLine { id: id.into(), text: text.into(), start: Some(s), end: Some(e), speaker_id: None, edit: None }
    }
    fn new(id: &str, text: &str, s: f64, e: f64) -> NewLine {
        NewLine { id: id.into(), text: text.into(), start: s, end: e }
    }

    #[test]
    fn normalizing_ignores_case_punctuation_and_spacing() {
        assert_eq!(normalize("  So, we ship  Friday. "), normalize("so we ship friday"));
    }

    #[test]
    fn matching_pairs_by_time_and_prefers_equal_words() {
        let o = vec![old("a", "we ship friday", 10.0, 14.0)];
        let n = vec![new("x", "we shipped on friday", 9.5, 12.0), new("y", "We ship Friday.", 11.0, 14.5)];
        let m = match_lines(&o, &n);
        assert_eq!(m.get(&0), Some(&1));
    }

    #[test]
    fn matching_needs_half_of_the_shorter_line() {
        let o = vec![old("a", "hello", 0.0, 10.0)];
        let n = vec![new("x", "hello", 9.0, 20.0)]; // overlap 1 s of a 10 s line
        assert!(match_lines(&o, &n).is_empty());
    }

    #[test]
    fn a_new_line_is_claimed_once() {
        let o = vec![old("a", "one", 0.0, 2.0), old("b", "two", 2.0, 4.0)];
        let n = vec![new("x", "one two", 0.0, 4.0)];
        assert_eq!(match_lines(&o, &n).len(), 1);
    }

    #[test]
    fn lines_without_times_never_match() {
        let mut o = old("a", "x", 0.0, 1.0);
        o.start = None;
        assert!(match_lines(&[o], &[new("x", "x", 0.0, 1.0)]).is_empty());
    }

    // ---- against the database -------------------------------------------------------------

    use crate::test_support::test_pool;
    use sqlx::SqlitePool;

    async fn seed_meeting(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES ('m1', 'Bergman call', datetime('now'), datetime('now'), '/tmp/x')")
            .execute(pool).await.unwrap();
        for (id, name) in [("sp-anna", "Anna"), ("sp-jonas", "Jonas")] {
            sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES (?, ?, datetime('now'), datetime('now'))")
                .bind(id).bind(name).execute(pool).await.unwrap();
        }
    }

    async fn put_line(pool: &SqlitePool, id: &str, text: &str, s: f64, e: f64, speaker: Option<&str>) {
        sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration, speaker_id) VALUES (?, 'm1', ?, 'x', ?, ?, ?, ?)")
            .bind(id).bind(text).bind(s).bind(e).bind(e - s).bind(speaker).execute(pool).await.unwrap();
    }

    /// Runs what `replace_lines` does around the delete, with the new lines given as data.
    async fn retranscribe(pool: &SqlitePool, fresh: &[(&str, &str, f64, f64)]) {
        let mut tx = pool.begin().await.unwrap();
        let snap = snapshot(&mut tx, "m1").await.unwrap();
        sqlx::query("DELETE FROM transcripts WHERE meeting_id = 'm1'").execute(&mut *tx).await.unwrap();
        let mut lines = vec![];
        for (id, text, s, e) in fresh {
            sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration) VALUES (?, 'm1', ?, 'x', ?, ?, ?)")
                .bind(id).bind(text).bind(s).bind(e).bind(e - s).execute(&mut *tx).await.unwrap();
            lines.push(new(id, text, *s, *e));
        }
        restore(&mut tx, "m1", &snap, &lines).await.unwrap();
        tx.commit().await.unwrap();
    }

    async fn edit(pool: &SqlitePool, line: &str, text: Option<&str>, speaker: Option<&str>) {
        sqlx::query("INSERT INTO transcript_edits (meeting_id, line_id, text, speaker_id, created_at) VALUES ('m1', ?, ?, ?, '2026-10-01T10:00:00Z')")
            .bind(line).bind(text).bind(speaker).execute(pool).await.unwrap();
    }

    async fn edit_for(pool: &SqlitePool, line: &str) -> Option<(Option<String>, Option<String>)> {
        sqlx::query_as("SELECT text, speaker_id FROM transcript_edits WHERE meeting_id = 'm1' AND line_id = ?")
            .bind(line).fetch_optional(pool).await.unwrap()
    }

    #[tokio::test]
    async fn a_correction_follows_its_line_when_the_words_and_time_match() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        put_line(&pool, "t1", "We agreed on the Bergman price.", 12.0, 16.4, Some("sp-anna")).await;
        put_line(&pool, "t2", "QA week is the real constraint", 17.0, 21.0, Some("sp-jonas")).await;
        edit(&pool, "t1", Some("We agreed on the Bergmann price."), None).await;
        // Same audio, the engine now writes slightly different timing and punctuation.
        retranscribe(&pool, &[
            ("n1", "We agreed on the Bergman price", 12.2, 16.1),
            ("n2", "QA week is the real constraint.", 17.1, 21.3),
        ]).await;

        assert_eq!(edit_for(&pool, "n1").await, Some((Some("We agreed on the Bergmann price.".into()), None)));
        assert!(detached_edits(&pool, "m1").await.unwrap().is_empty());
        let speakers: Vec<Option<String>> = sqlx::query_scalar("SELECT speaker_id FROM transcripts WHERE meeting_id = 'm1' ORDER BY audio_start_time")
            .fetch_all(&pool).await.unwrap();
        assert_eq!(speakers, vec![Some("sp-anna".into()), Some("sp-jonas".into())]);
        let created: String = sqlx::query_scalar("SELECT created_at FROM transcript_edits WHERE line_id = 'n1'").fetch_one(&pool).await.unwrap();
        assert_eq!(created, "2026-10-01T10:00:00Z", "the correction keeps its date");
    }

    #[tokio::test]
    async fn a_text_correction_is_parked_when_the_engine_wrote_other_words() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        put_line(&pool, "t1", "send it to Yonas by Friday", 30.0, 33.0, Some("sp-anna")).await;
        edit(&pool, "t1", Some("Send it to Jonas by Friday."), Some("sp-jonas")).await;
        retranscribe(&pool, &[("n1", "send it to Jonah's by Friday", 30.0, 33.2)]).await;

        // The wording is not carried (it was written against other words) ...
        let kept = edit_for(&pool, "n1").await.expect("the speaker part is kept");
        assert_eq!(kept, (None, Some("sp-jonas".into())));
        // ... but the whole correction is retrievable.
        let parked = detached_edits(&pool, "m1").await.unwrap();
        assert_eq!(parked.len(), 1);
        assert_eq!(parked[0].reason, "text_changed");
        assert_eq!(parked[0].original_text, "send it to Yonas by Friday");
        assert_eq!(parked[0].text.as_deref(), Some("Send it to Jonas by Friday."));
        assert_eq!(parked[0].speaker_id.as_deref(), Some("sp-jonas"));
    }

    #[tokio::test]
    async fn a_correction_with_no_line_at_its_time_is_parked_not_lost() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        put_line(&pool, "t1", "mumbled bit", 100.0, 103.0, None).await;
        edit(&pool, "t1", Some("Bergman is out."), None).await;
        // The new transcript heard nothing there.
        retranscribe(&pool, &[("n1", "something else entirely", 0.0, 4.0)]).await;
        assert!(edit_for(&pool, "n1").await.is_none());
        let parked = detached_edits(&pool, "m1").await.unwrap();
        assert_eq!(parked.len(), 1);
        assert_eq!(parked[0].reason, "no_match");
        assert_eq!(parked[0].text.as_deref(), Some("Bergman is out."));
        assert_eq!((parked[0].line_start, parked[0].line_end), (Some(100.0), Some(103.0)));
    }

    #[tokio::test]
    async fn a_speaker_only_edit_follows_the_time_even_if_the_words_changed() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        put_line(&pool, "t1", "okay", 5.0, 6.0, Some("sp-anna")).await;
        edit(&pool, "t1", None, Some("sp-jonas")).await;
        retranscribe(&pool, &[("n1", "Okay, so", 5.0, 6.2)]).await;
        assert_eq!(edit_for(&pool, "n1").await, Some((None, Some("sp-jonas".into()))));
        assert!(detached_edits(&pool, "m1").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn quotes_keep_their_text_and_follow_their_line() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        put_line(&pool, "t1", "We cannot ship without QA.", 50.0, 54.0, None).await;
        put_line(&pool, "t2", "Gone from the new transcript", 200.0, 204.0, None).await;
        for (id, line, text) in [("q1", "t1", "We cannot ship without QA."), ("q2", "t2", "Gone from the new transcript")] {
            sqlx::query("INSERT INTO quotes (id, meeting_id, line_id, start_seconds, end_seconds, speaker_name, text, created_at) VALUES (?, 'm1', ?, 0, 1, 'Anna', ?, 'x')")
                .bind(id).bind(line).bind(text).execute(&pool).await.unwrap();
        }
        retranscribe(&pool, &[("n1", "We cannot ship without QA", 50.0, 54.1)]).await;
        let rows: Vec<(String, Option<String>, String)> = sqlx::query_as("SELECT id, line_id, text FROM quotes ORDER BY id").fetch_all(&pool).await.unwrap();
        assert_eq!(rows[0], ("q1".into(), Some("n1".into()), "We cannot ship without QA.".into()));
        assert_eq!(rows[1], ("q2".into(), None, "Gone from the new transcript".into()));
    }

    #[tokio::test]
    async fn uncorrected_sessions_are_unchanged_by_the_carry_over() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        put_line(&pool, "t1", "plain", 0.0, 2.0, None).await;
        retranscribe(&pool, &[("n1", "plain", 0.0, 2.0)]).await;
        let n: i64 = sqlx::query_scalar("SELECT (SELECT COUNT(*) FROM transcript_edits) + (SELECT COUNT(*) FROM transcript_edits_detached)")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(n, 0);
    }

    #[tokio::test]
    async fn deleting_the_meeting_takes_the_parked_corrections_with_it() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        put_line(&pool, "t1", "x", 10.0, 12.0, None).await;
        edit(&pool, "t1", Some("y"), None).await;
        retranscribe(&pool, &[("n1", "z", 90.0, 92.0)]).await;
        assert_eq!(detached_edits(&pool, "m1").await.unwrap().len(), 1);
        let mut conn = pool.acquire().await.unwrap();
        crate::settings::privacy::erasure::delete_session_rows(&mut conn, "m1").await.unwrap();
        drop(conn);
        assert!(detached_edits(&pool, "m1").await.unwrap().is_empty());
    }
}
