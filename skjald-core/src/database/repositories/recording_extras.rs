use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::{Error as SqlxError, FromRow, SqlitePool};
use uuid::Uuid;
use crate::sync::journal::{self, ObjectKind};

/// What the recording screen collects beside the audio: the consent record,
/// markers, gaps and typed notes. Held in the webview while recording (there is
/// no meeting row yet) and written in one go once the recording is saved.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecordingExtras {
    pub consent: Option<ConsentRecord>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub gaps: Vec<Gap>,
    #[serde(default)]
    pub notes: Vec<TypedNote>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConsentRecord {
    /// RFC3339: when "I announced it — keep recording" was tapped.
    pub announced_at: String,
    /// Device region the wording was chosen for ("DK", "DE", …).
    pub region: String,
    /// BCP 47 language of the wording ("da", "de", "en").
    pub language: String,
    /// The announcement exactly as shown.
    pub wording: String,
    /// Everyone had to agree before anything was kept (see `consent::RULES`).
    /// Absent in records written before v4, where it reads as false.
    #[serde(default)]
    pub strict: bool,
    /// Who was asked, and whether they agreed. Empty where nobody is asked one by one.
    #[serde(default)]
    pub participants: Vec<ConsentParticipant>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ConsentParticipant {
    pub name: String,
    pub agreed: bool,
}

impl ConsentRecord {
    /// "Everyone agreed: Mette, Jonas" when all did, else "Agreed: Mette (1 of 3)"
    /// and who did not. `None` when no participants were recorded.
    pub fn tally(&self) -> Option<String> {
        if self.participants.is_empty() {
            return None;
        }
        let names = |agreed: bool| {
            self.participants.iter().filter(|p| p.agreed == agreed).map(|p| p.name.as_str()).collect::<Vec<_>>()
        };
        let (yes, no) = (names(true), names(false));
        Some(if no.is_empty() {
            format!("Everyone agreed: {}", yes.join(", "))
        } else {
            format!(
                "Agreed: {} of {}{} · Did not agree: {}",
                yes.len(),
                self.participants.len(),
                if yes.is_empty() { String::new() } else { format!(" ({})", yes.join(", ")) },
                no.join(", ")
            )
        })
    }
}

/// A `meeting_consent` row as stored: `participants` is JSON text.
#[derive(FromRow)]
struct ConsentRow {
    announced_at: String,
    region: String,
    language: String,
    wording: String,
    strict: bool,
    participants: String,
}

impl From<ConsentRow> for ConsentRecord {
    fn from(r: ConsentRow) -> Self {
        Self {
            announced_at: r.announced_at,
            region: r.region,
            language: r.language,
            wording: r.wording,
            strict: r.strict,
            // Unreadable JSON is treated as "not recorded" rather than losing the record.
            participants: serde_json::from_str(&r.participants).unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, PartialEq)]
pub struct Marker {
    /// Seconds into the recording.
    pub t: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, PartialEq)]
pub struct Gap {
    /// Seconds into the recording where capture stopped.
    pub t: f64,
    /// Seconds not captured.
    pub duration: f64,
    /// "call" today; room for others later.
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, PartialEq)]
pub struct TypedNote {
    /// Seconds into the recording when the note was written.
    pub t: f64,
    pub text: String,
}

/// `TypedNote::t` for a note added after the recording (shown without a moment).
pub const NOTE_AFTERWARDS: f64 = -1.0;

/// The calendar event a session was recorded for: the provider's event id and which provider
/// ('apple' | 'google' | 'microsoft'). Stored on the meeting row (`calendar_event_id`,
/// `calendar_source`). A later feature writes the outcome back to the event; nothing does yet.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEventLink {
    pub id: String,
    pub source: String,
    /// The other attendees' names (the person themself is not in it), kept as one-tap names for
    /// the session's speakers (`calendar_attendees`, JSON). Empty when there are none.
    #[serde(default)]
    pub attendees: Vec<String>,
}

/// At most this many attendees, each at most `MAX_ATTENDEE_LEN` characters.
const MAX_ATTENDEES: usize = 20;
const MAX_ATTENDEE_LEN: usize = 120;

/// Trimmed, non-empty, de-duplicated (ignoring case), clipped and capped.
pub fn clean_attendees<S: AsRef<str>>(names: &[S]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for raw in names {
        let name: String = raw.as_ref().trim().chars().take(MAX_ATTENDEE_LEN).collect::<String>().trim().to_string();
        if name.is_empty() || kept.iter().any(|k| k.to_lowercase() == name.to_lowercase()) {
            continue;
        }
        kept.push(name);
        if kept.len() >= MAX_ATTENDEES {
            break;
        }
    }
    kept
}

/// An id longer than this is not an event id.
const MAX_EVENT_ID_LEN: usize = 1024;

impl CalendarEventLink {
    /// A link from what the webview or a reminder sends. `None` for a blank or oversized id or a
    /// source that is not one of the three calendars, so junk never reaches the database.
    pub fn parse(id: &str, source: &str) -> Option<Self> {
        let id = id.trim();
        let source = source.trim().to_ascii_lowercase();
        if id.is_empty() || id.len() > MAX_EVENT_ID_LEN || !matches!(source.as_str(), "apple" | "google" | "microsoft") {
            return None;
        }
        Some(Self { id: id.to_string(), source, attendees: Vec::new() })
    }

    /// The same link with the event's other attendees (cleaned).
    pub fn with_attendees<S: AsRef<str>>(mut self, names: &[S]) -> Self {
        self.attendees = clean_attendees(names);
        self
    }

    /// Links `meeting_id` to this event.
    pub async fn store(&self, pool: &SqlitePool, meeting_id: &str) -> Result<(), SqlxError> {
        let attendees = (!self.attendees.is_empty()).then(|| serde_json::to_string(&self.attendees).unwrap_or_default());
        sqlx::query("UPDATE meetings SET calendar_event_id = ?, calendar_source = ?, calendar_attendees = ? WHERE id = ?")
            .bind(&self.id)
            .bind(&self.source)
            .bind(attendees)
            .bind(meeting_id)
            .execute(pool)
            .await?;
        Ok(())
    }

    /// How many other people the linked event lists, or 0 when there is no event or no list. Counts
    /// every stored entry, including one erasure scrubbed: that person was still invited, and a
    /// count that is too low would fold a real voice away.
    pub async fn invitee_count(pool: &SqlitePool, meeting_id: &str) -> usize {
        let row: Option<(Option<String>, Option<String>)> =
            sqlx::query_as("SELECT calendar_event_id, calendar_attendees FROM meetings WHERE id = ?")
                .bind(meeting_id)
                .fetch_optional(pool)
                .await
                .ok()
                .flatten();
        match row {
            Some((Some(_), Some(attendees))) => serde_json::from_str::<Vec<String>>(&attendees).map(|v| v.len()).unwrap_or(0),
            _ => 0,
        }
    }

    /// The event a session was recorded for, if it was started from one.
    pub async fn load(pool: &SqlitePool, meeting_id: &str) -> Result<Option<Self>, SqlxError> {
        let row: Option<(Option<String>, Option<String>, Option<String>)> =
            sqlx::query_as("SELECT calendar_event_id, calendar_source, calendar_attendees FROM meetings WHERE id = ?")
                .bind(meeting_id)
                .fetch_optional(pool)
                .await?;
        Ok(row.and_then(|(id, source, attendees)| {
            let link = Self::parse(&id?, &source?)?;
            // Unreadable JSON reads as "no attendees". A name erasure scrubbed is not offered.
            let names: Vec<String> = attendees.and_then(|a| serde_json::from_str(&a).ok()).unwrap_or_default();
            let names: Vec<String> = names.into_iter().filter(|n| !n.contains(crate::markers::MARKER)).collect();
            Some(link.with_attendees(&names))
        }))
    }
}

pub struct RecordingExtrasRepository;

impl RecordingExtrasRepository {
    /// Writes a saved recording's extras. Replaces anything stored before for
    /// this meeting, so a retried save cannot duplicate markers or notes.
    pub async fn save(pool: &SqlitePool, meeting_id: &str, extras: &RecordingExtras) -> Result<(), SqlxError> {
        let now = Utc::now();
        let mut tx = pool.begin().await?;

        for table in ["meeting_markers", "meeting_gaps", "meeting_typed_notes", "meeting_consent"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE meeting_id = ?"))
                .bind(meeting_id)
                .execute(&mut *tx)
                .await?;
        }

        if let Some(c) = &extras.consent {
            sqlx::query(
                "INSERT INTO meeting_consent (meeting_id, announced_at, region, language, wording, strict, participants, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(meeting_id)
            .bind(&c.announced_at)
            .bind(&c.region)
            .bind(&c.language)
            .bind(&c.wording)
            .bind(c.strict)
            .bind(serde_json::to_string(&c.participants).unwrap_or_else(|_| "[]".to_string()))
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        for m in &extras.markers {
            sqlx::query("INSERT INTO meeting_markers (id, meeting_id, t, created_at) VALUES (?, ?, ?, ?)")
                .bind(Uuid::new_v4().to_string())
                .bind(meeting_id)
                .bind(m.t)
                .bind(now)
                .execute(&mut *tx)
                .await?;
        }
        for g in &extras.gaps {
            sqlx::query("INSERT INTO meeting_gaps (id, meeting_id, t, duration, reason, created_at) VALUES (?, ?, ?, ?, ?, ?)")
                .bind(Uuid::new_v4().to_string())
                .bind(meeting_id)
                .bind(g.t)
                .bind(g.duration)
                .bind(&g.reason)
                .bind(now)
                .execute(&mut *tx)
                .await?;
        }
        for n in extras.notes.iter().filter(|n| !n.text.trim().is_empty()) {
            sqlx::query("INSERT INTO meeting_typed_notes (id, meeting_id, t, text, created_at) VALUES (?, ?, ?, ?, ?)")
                .bind(Uuid::new_v4().to_string())
                .bind(meeting_id)
                .bind(n.t)
                .bind(n.text.trim())
                .bind(now)
                .execute(&mut *tx)
                .await?;
        }

        tx.commit().await
    }

    /// A note added after the recording, from the session ("Add a note"). It has
    /// no moment in the recording, so `t` is `NOTE_AFTERWARDS`.
    pub async fn add_note(pool: &SqlitePool, meeting_id: &str, text: &str) -> Result<TypedNote, SqlxError> {
        let text = text.trim();
        let id = Uuid::new_v4().to_string();
        let mut tx = pool.begin().await?;
        sqlx::query("INSERT INTO meeting_typed_notes (id, meeting_id, t, text, created_at) VALUES (?, ?, ?, ?, ?)")
            .bind(&id)
            .bind(meeting_id)
            .bind(NOTE_AFTERWARDS)
            .bind(text)
            .bind(Utc::now())
            .execute(&mut *tx)
            .await?;
        // Dormant: nothing is recorded unless sync is on.
        journal::record_upsert(&mut tx, ObjectKind::Typed, &journal::ids::typed(meeting_id, &id)).await?;
        tx.commit().await?;
        Ok(TypedNote { t: NOTE_AFTERWARDS, text: text.to_string() })
    }

    /// Rewrites the text of a typed note. With sync on, two devices doing this at once keep the
    /// losing text as another version of the note (`sync::objects::other_versions`).
    pub async fn edit_note(pool: &SqlitePool, note_id: &str, text: &str) -> Result<bool, SqlxError> {
        let mut tx = pool.begin().await?;
        let meeting: Option<String> = sqlx::query_scalar("SELECT meeting_id FROM meeting_typed_notes WHERE id = ?").bind(note_id).fetch_optional(&mut *tx).await?;
        let Some(meeting_id) = meeting else { return Ok(false) };
        sqlx::query("UPDATE meeting_typed_notes SET text = ? WHERE id = ?").bind(text.trim()).bind(note_id).execute(&mut *tx).await?;
        journal::record_upsert(&mut tx, ObjectKind::Typed, &journal::ids::typed(&meeting_id, note_id)).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn load(pool: &SqlitePool, meeting_id: &str) -> Result<RecordingExtras, SqlxError> {
        let consent = sqlx::query_as::<_, ConsentRow>(
            "SELECT announced_at, region, language, wording, strict, participants FROM meeting_consent WHERE meeting_id = ?",
        )
        .bind(meeting_id)
        .fetch_optional(pool)
        .await?
        .map(ConsentRecord::from);
        let markers = sqlx::query_as::<_, Marker>("SELECT t FROM meeting_markers WHERE meeting_id = ? ORDER BY t")
            .bind(meeting_id)
            .fetch_all(pool)
            .await?;
        let gaps = sqlx::query_as::<_, Gap>(
            "SELECT t, duration, reason FROM meeting_gaps WHERE meeting_id = ? ORDER BY t",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;
        let notes = sqlx::query_as::<_, TypedNote>(
            "SELECT t, text FROM meeting_typed_notes WHERE meeting_id = ? ORDER BY (t < 0), t, created_at",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;
        Ok(RecordingExtras { consent, markers, gaps, notes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    async fn meeting(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'Standup', ?, ?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(pool)
            .await
            .unwrap();
    }

    fn extras() -> RecordingExtras {
        RecordingExtras {
            consent: Some(ConsentRecord {
                announced_at: "2026-07-28T14:02:07+00:00".into(),
                region: "DK".into(),
                language: "da".into(),
                wording: "Jeg optager det her møde. Optagelsen og referatet bliver på min telefon.".into(),
                strict: false,
                participants: vec![],
            }),
            markers: vec![Marker { t: 1274.0 }, Marker { t: 1293.5 }],
            gaps: vec![Gap { t: 1280.0, duration: 100.0, reason: "call".into() }],
            notes: vec![
                TypedNote { t: 252.0, text: "Bergman price — decide today".into() },
                TypedNote { t: 300.0, text: "   ".into() },
            ],
        }
    }

    #[test]
    fn a_calendar_link_needs_an_id_and_a_known_source() {
        assert_eq!(
            CalendarEventLink::parse("  AB12:cd  ", "Apple"),
            Some(CalendarEventLink { id: "AB12:cd".into(), source: "apple".into(), attendees: vec![] })
        );
        assert!(CalendarEventLink::parse("", "google").is_none());
        assert!(CalendarEventLink::parse("   ", "google").is_none());
        assert!(CalendarEventLink::parse("abc", "notion").is_none());
        assert!(CalendarEventLink::parse(&"x".repeat(MAX_EVENT_ID_LEN + 1), "microsoft").is_none());
    }

    #[tokio::test]
    async fn the_calendar_link_round_trips_and_is_null_for_other_sessions() {
        let pool = test_pool().await;
        meeting(&pool).await;
        assert_eq!(CalendarEventLink::load(&pool, "m1").await.unwrap(), None);
        let link = CalendarEventLink::parse("evt-1", "google").unwrap();
        link.store(&pool, "m1").await.unwrap();
        assert_eq!(CalendarEventLink::load(&pool, "m1").await.unwrap(), Some(link));
        assert_eq!(CalendarEventLink::load(&pool, "missing").await.unwrap(), None);
    }

    #[tokio::test]
    async fn the_invitee_count_is_zero_without_an_event_or_a_list_and_counts_a_scrubbed_name() {
        let pool = test_pool().await;
        meeting(&pool).await;
        assert_eq!(CalendarEventLink::invitee_count(&pool, "m1").await, 0, "no event");
        CalendarEventLink::parse("evt-1", "apple").unwrap().store(&pool, "m1").await.unwrap();
        assert_eq!(CalendarEventLink::invitee_count(&pool, "m1").await, 0, "an event with no list");
        CalendarEventLink::parse("evt-1", "apple").unwrap().with_attendees(&["Mette", "Jonas"]).store(&pool, "m1").await.unwrap();
        assert_eq!(CalendarEventLink::invitee_count(&pool, "m1").await, 2);
        let scrubbed = format!("Jonas {}", crate::markers::MARKER);
        CalendarEventLink::parse("evt-1", "apple").unwrap().with_attendees(&["Mette", scrubbed.as_str()]).store(&pool, "m1").await.unwrap();
        assert_eq!(CalendarEventLink::invitee_count(&pool, "m1").await, 2, "an erased name was still invited");
        assert_eq!(CalendarEventLink::invitee_count(&pool, "missing").await, 0);
    }

    #[test]
    fn attendees_are_trimmed_deduplicated_and_capped() {
        let names = ["  Mette ", "", "mette", "Jonas", "   "];
        assert_eq!(clean_attendees(&names), vec!["Mette".to_string(), "Jonas".to_string()]);
        let many: Vec<String> = (0..50).map(|i| format!("Person {i}")).collect();
        assert_eq!(clean_attendees(&many).len(), MAX_ATTENDEES);
    }

    #[tokio::test]
    async fn the_attendees_round_trip_and_stay_empty_without_any() {
        let pool = test_pool().await;
        meeting(&pool).await;
        let link = CalendarEventLink::parse("evt-1", "apple").unwrap().with_attendees(&["Mette Hansen", "Jonas"]);
        link.store(&pool, "m1").await.unwrap();
        let loaded = CalendarEventLink::load(&pool, "m1").await.unwrap().unwrap();
        assert_eq!(loaded.attendees, vec!["Mette Hansen".to_string(), "Jonas".to_string()]);

        // A link without attendees stores NULL, and a session from before the column reads as none.
        CalendarEventLink::parse("evt-2", "apple").unwrap().store(&pool, "m1").await.unwrap();
        let (raw,): (Option<String>,) = sqlx::query_as("SELECT calendar_attendees FROM meetings WHERE id = 'm1'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(raw, None);
        assert!(CalendarEventLink::load(&pool, "m1").await.unwrap().unwrap().attendees.is_empty());
    }

    #[tokio::test]
    async fn deleting_the_meeting_takes_its_attendees_with_it() {
        let pool = test_pool().await;
        meeting(&pool).await;
        CalendarEventLink::parse("evt-1", "google").unwrap().with_attendees(&["Mette"]).store(&pool, "m1").await.unwrap();
        sqlx::query("DELETE FROM meetings WHERE id = 'm1'").execute(&pool).await.unwrap();
        assert_eq!(CalendarEventLink::load(&pool, "m1").await.unwrap(), None);
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM meetings WHERE calendar_attendees IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 0);
    }

    #[tokio::test]
    async fn round_trips_and_drops_blank_notes() {
        let pool = test_pool().await;
        meeting(&pool).await;
        RecordingExtrasRepository::save(&pool, "m1", &extras()).await.unwrap();

        let loaded = RecordingExtrasRepository::load(&pool, "m1").await.unwrap();
        let mut expected = extras();
        expected.notes.truncate(1);
        assert_eq!(loaded, expected);
    }

    #[tokio::test]
    async fn saving_again_replaces_instead_of_duplicating() {
        let pool = test_pool().await;
        meeting(&pool).await;
        RecordingExtrasRepository::save(&pool, "m1", &extras()).await.unwrap();
        RecordingExtrasRepository::save(&pool, "m1", &extras()).await.unwrap();

        let loaded = RecordingExtrasRepository::load(&pool, "m1").await.unwrap();
        assert_eq!(loaded.markers.len(), 2);
        assert_eq!(loaded.notes.len(), 1);
    }

    #[tokio::test]
    async fn deleting_the_meeting_removes_its_extras() {
        let pool = test_pool().await;
        meeting(&pool).await;
        RecordingExtrasRepository::save(&pool, "m1", &extras()).await.unwrap();
        sqlx::query("DELETE FROM meetings WHERE id = 'm1'").execute(&pool).await.unwrap();

        let loaded = RecordingExtrasRepository::load(&pool, "m1").await.unwrap();
        assert_eq!(loaded, RecordingExtras::default());
    }

    fn participant(name: &str, agreed: bool) -> ConsentParticipant {
        ConsentParticipant { name: name.into(), agreed }
    }

    #[tokio::test]
    async fn strict_consent_and_participants_round_trip() {
        let pool = test_pool().await;
        meeting(&pool).await;
        let mut e = extras();
        let c = e.consent.as_mut().unwrap();
        c.region = "DE".into();
        c.strict = true;
        c.participants = vec![participant("Mette", true), participant("Jonas", true)];
        RecordingExtrasRepository::save(&pool, "m1", &e).await.unwrap();

        let loaded = RecordingExtrasRepository::load(&pool, "m1").await.unwrap().consent.unwrap();
        assert!(loaded.strict);
        assert_eq!(loaded.participants, vec![participant("Mette", true), participant("Jonas", true)]);
    }

    #[tokio::test]
    async fn a_row_written_before_v4_reads_as_not_strict_with_nobody_listed() {
        let pool = test_pool().await;
        meeting(&pool).await;
        // The v2 insert: no strict, no participants.
        sqlx::query(
            "INSERT INTO meeting_consent (meeting_id, announced_at, region, language, wording, created_at)
             VALUES ('m1', '2026-07-28T14:02:07+00:00', 'DK', 'da', 'Jeg optager', ?)",
        )
        .bind(Utc::now())
        .execute(&pool)
        .await
        .unwrap();

        let loaded = RecordingExtrasRepository::load(&pool, "m1").await.unwrap().consent.unwrap();
        assert!(!loaded.strict);
        assert!(loaded.participants.is_empty());
        assert_eq!(loaded.tally(), None);
    }

    #[test]
    fn an_old_payload_without_the_new_fields_still_parses() {
        let old = r#"{"announcedAt":"2026-07-28T14:02:07+00:00","region":"DK","language":"da","wording":"x"}"#;
        let c: ConsentRecord = serde_json::from_str(old).unwrap();
        assert!(!c.strict && c.participants.is_empty());
        let round = serde_json::to_value(&c).unwrap();
        assert_eq!(round["strict"], false);
        assert_eq!(round["participants"], serde_json::json!([]));
    }

    #[test]
    fn the_tally_names_who_agreed() {
        let mut c = ConsentRecord::default();
        assert_eq!(c.tally(), None);
        c.participants = vec![participant("Mette", true), participant("Jonas", true), participant("Anders", true)];
        assert_eq!(c.tally().unwrap(), "Everyone agreed: Mette, Jonas, Anders");
        c.participants[2].agreed = false;
        assert_eq!(c.tally().unwrap(), "Agreed: 2 of 3 (Mette, Jonas) · Did not agree: Anders");
        c.participants.iter_mut().for_each(|p| p.agreed = false);
        assert_eq!(c.tally().unwrap(), "Agreed: 0 of 3 · Did not agree: Mette, Jonas, Anders");
    }
}
