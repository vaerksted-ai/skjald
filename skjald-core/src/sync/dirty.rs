//! Which parts of which meeting changed since the engine last looked (docs/SYNC_DESIGN.md section 5,
//! "Reconcile pass"; the scale work).
//!
//! The reconcile pass used to compare every object of every meeting with the base on every run, which
//! reads all transcript text each time. It is now incremental: SQL triggers note *that* a part of a
//! meeting changed (`sync_dirty`, one tiny upsert per write), and the reconcile pass reads only what
//! was noted.
//!
//! - **Sync off costs nothing.** The triggers do not exist until [`install`] runs, which only the
//!   engine does once sync is on; [`uninstall`] drops them whenever it goes off. A database that never
//!   syncs has no trigger, writes no row here and behaves byte for byte as it did.
//! - **No write path can be forgotten.** A trigger sees the recording save, the Watch import, a
//!   diarization pass, an erasure: anything that touches the tables, including writes made by code
//!   that has never heard of sync.
//! - **A mark is cleared only if nothing changed after it was read** (`seq`), in the same transaction
//!   that journals what was found. A crash anywhere leaves the mark; a write that races the pass
//!   re-marks and is looked at again.
//! - **A periodic full sweep** ([`SWEEP_EVERY_DAYS`]) marks everything again, so a table this module
//!   does not watch yet could never stay out of sync for long. `scale_tests` checks that every table
//!   the objects read from is watched.

use sqlx::SqliteConnection;

/// How often every meeting is looked at again, whatever the triggers say.
pub const SWEEP_EVERY_DAYS: i64 = 7;

/// The group that stands for "everything of this meeting" (first enable, the sweep, a wider history).
pub const ALL: &str = "all";

/// (table, column holding the meeting id, the group an INSERT / UPDATE / DELETE marks).
/// `meetings` and `transcripts` are special-cased below.
const WATCHED: [(&str, &str, &str); 7] = [
    ("transcript_edits", "meeting_id", "edits"),
    ("quotes", "meeting_id", "quotes"),
    ("meeting_typed_notes", "meeting_id", "typed"),
    ("outcome_ticks", "meeting_id", "ticks"),
    ("summary_processes", "meeting_id", "outcome"),
    ("meeting_markers", "meeting_id", "markers"),
    ("meeting_gaps", "meeting_id", "gaps"),
];

/// Every group a trigger can mark, besides [`ALL`].
pub const GROUPS: [&str; 9] = ["meeting", "lines", "edits", "quotes", "typed", "ticks", "outcome", "markers", "gaps"];

fn mark(meeting_expr: &str, group: &str) -> String {
    format!(
        "INSERT INTO sync_dirty (meeting_id, grp, seq) VALUES ({meeting_expr}, '{group}', 1)
         ON CONFLICT(meeting_id, grp) DO UPDATE SET seq = seq + 1;"
    )
}

/// `(trigger name, CREATE statement)` for every trigger.
fn definitions() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut add = |name: String, event: &str, table: &str, body: String| {
        let when = if name == "sync_dirty_meetings_upd" { " FOR EACH ROW WHEN NEW.origin_device_id IS OLD.origin_device_id" } else { "" };
        let sql = format!("CREATE TRIGGER IF NOT EXISTS {name} AFTER {event} ON {table}{when} BEGIN {body} END");
        out.push((name, sql));
    };
    // The meeting row itself (title, tag, times, calendar link ...). A delete is the person's or the
    // retention schedule's and is journaled (or deliberately not) by its own path.
    add("sync_dirty_meetings_ins".into(), "INSERT", "meetings", mark("NEW.id", "meeting"));
    // Not when only `origin_device_id` changed: reading a meeting for sync stamps it once, and that must not
    // make the pass that read it look again.
    add(
        "sync_dirty_meetings_upd".into(),
        "UPDATE",
        "meetings",
        format!("{}", mark("NEW.id", "meeting")).replacen("INSERT INTO", "INSERT INTO", 1),
    );
    // Transcript lines. New or removed lines also change the meeting's length (the hour cap counts it).
    add("sync_dirty_transcripts_ins".into(), "INSERT", "transcripts", format!("{} {}", mark("NEW.meeting_id", "lines"), mark("NEW.meeting_id", "meeting")));
    add("sync_dirty_transcripts_upd".into(), "UPDATE", "transcripts", mark("NEW.meeting_id", "lines"));
    add("sync_dirty_transcripts_del".into(), "DELETE", "transcripts", format!("{} {}", mark("OLD.meeting_id", "lines"), mark("OLD.meeting_id", "meeting")));
    for (table, col, group) in WATCHED {
        add(format!("sync_dirty_{table}_ins"), "INSERT", table, mark(&format!("NEW.{col}"), group));
        add(format!("sync_dirty_{table}_upd"), "UPDATE", table, mark(&format!("NEW.{col}"), group));
        add(format!("sync_dirty_{table}_del"), "DELETE", table, mark(&format!("OLD.{col}"), group));
    }
    // A speaker got a name: it travels as text inside the lines and corrections that show it.
    add(
        "sync_dirty_speakers_name".into(),
        "UPDATE OF display_name",
        "speakers",
        "INSERT INTO sync_dirty (meeting_id, grp, seq)
           SELECT meeting_id, 'lines', 1 FROM (SELECT DISTINCT meeting_id FROM transcripts WHERE speaker_id = NEW.id) WHERE true
           ON CONFLICT(meeting_id, grp) DO UPDATE SET seq = seq + 1;
         INSERT INTO sync_dirty (meeting_id, grp, seq)
           SELECT meeting_id, 'edits', 1 FROM (SELECT DISTINCT meeting_id FROM transcript_edits WHERE speaker_id = NEW.id) WHERE true
           ON CONFLICT(meeting_id, grp) DO UPDATE SET seq = seq + 1;"
            .to_string(),
    );
    out
}

/// Names of the triggers (for the "is it installed" check and for dropping them).
pub fn trigger_names() -> Vec<String> {
    definitions().into_iter().map(|(n, _)| n).collect()
}

/// The tables whose writes mark something (for the test that every table the objects read is watched).
pub fn watched_tables() -> Vec<&'static str> {
    let mut v = vec!["meetings", "transcripts", "speakers"];
    v.extend(WATCHED.iter().map(|w| w.0));
    v
}

async fn installed_count(conn: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'sync\\_dirty\\_%' ESCAPE '\\'")
        .fetch_one(conn)
        .await
}

/// Installs the triggers if they are not all there. When they were not, every meeting is marked
/// [`ALL`] (changes made while they were absent are unknown). Returns whether anything was installed.
pub async fn install(conn: &mut SqliteConnection) -> Result<bool, sqlx::Error> {
    let defs = definitions();
    if installed_count(conn).await? == defs.len() as i64 {
        return Ok(false);
    }
    for (_, sql) in &defs {
        sqlx::query(sql).execute(&mut *conn).await?;
    }
    mark_all(conn).await?;
    Ok(true)
}

/// Drops the triggers and forgets what they noted. Sync off means no trigger and no row.
pub async fn uninstall(conn: &mut SqliteConnection) -> Result<(), sqlx::Error> {
    for name in trigger_names() {
        sqlx::query(&format!("DROP TRIGGER IF EXISTS {name}")).execute(&mut *conn).await?;
    }
    sqlx::query("DELETE FROM sync_dirty").execute(conn).await?;
    Ok(())
}

/// Every meeting must be looked at again (first enable, the weekly sweep, a wider history window).
pub async fn mark_all(conn: &mut SqliteConnection) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO sync_dirty (meeting_id, grp, seq) SELECT id, 'all', 1 FROM meetings WHERE true ON CONFLICT(meeting_id, grp) DO UPDATE SET seq = seq + 1")
        .execute(conn)
        .await?;
    Ok(())
}

/// One meeting's marks as read: the groups and the `seq` each had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirty {
    pub meeting_id: String,
    pub groups: Vec<(String, i64)>,
}

impl Dirty {
    pub fn all(&self) -> bool {
        self.groups.iter().any(|(g, _)| g == ALL)
    }
    pub fn has(&self, group: &str) -> bool {
        self.all() || self.groups.iter().any(|(g, _)| g == group)
    }
}

/// Up to `limit` marked meetings with an id after `after` (ascending), read only. A caller that walks
/// the set once passes the last id it saw, so a meeting that is re-marked all the time (the one being
/// recorded) cannot keep a pass from ending.
pub async fn take(conn: &mut SqliteConnection, after: &str, limit: usize) -> Result<Vec<Dirty>, sqlx::Error> {
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT meeting_id, grp, seq FROM sync_dirty
         WHERE meeting_id IN (SELECT DISTINCT meeting_id FROM sync_dirty WHERE meeting_id > ?1 ORDER BY meeting_id LIMIT ?2)
         ORDER BY meeting_id, grp",
    )
    .bind(after)
    .bind(limit as i64)
    .fetch_all(conn)
    .await?;
    let mut out: Vec<Dirty> = Vec::new();
    for (m, g, s) in rows {
        match out.last_mut() {
            Some(d) if d.meeting_id == m => d.groups.push((g, s)),
            _ => out.push(Dirty { meeting_id: m, groups: vec![(g, s)] }),
        }
    }
    Ok(out)
}

/// Clears the marks that were read, unless a write marked them again since.
pub async fn clear(conn: &mut SqliteConnection, d: &Dirty) -> Result<(), sqlx::Error> {
    for (g, s) in &d.groups {
        sqlx::query("DELETE FROM sync_dirty WHERE meeting_id = ? AND grp = ? AND seq = ?").bind(&d.meeting_id).bind(g).bind(s).execute(&mut *conn).await?;
    }
    Ok(())
}

/// What is marked for one meeting right now.
pub async fn snapshot_of(conn: &mut SqliteConnection, meeting_id: &str) -> Result<Vec<(String, i64)>, sqlx::Error> {
    sqlx::query_as("SELECT grp, seq FROM sync_dirty WHERE meeting_id = ?").bind(meeting_id).fetch_all(conn).await
}

/// Forgets the marks a merge made by writing the rows it merged. Used by `apply` inside its
/// transaction: marks that existed before it started are somebody else's change and stay.
pub async fn forget_marks_made_since(conn: &mut SqliteConnection, meeting_id: &str, before: &[(String, i64)]) -> Result<(), sqlx::Error> {
    let now = snapshot_of(conn, meeting_id).await?;
    for (g, _) in now {
        if !before.iter().any(|(b, _)| *b == g) {
            sqlx::query("DELETE FROM sync_dirty WHERE meeting_id = ? AND grp = ?").bind(meeting_id).bind(g).execute(&mut *conn).await?;
        }
    }
    Ok(())
}

pub async fn count(conn: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT COUNT(*) FROM sync_dirty").fetch_one(conn).await
}
