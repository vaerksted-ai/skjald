use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::{Error as SqlxError, FromRow, SqlitePool};
use uuid::Uuid;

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

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, PartialEq)]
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
                "INSERT INTO meeting_consent (meeting_id, announced_at, region, language, wording, created_at)
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(meeting_id)
            .bind(&c.announced_at)
            .bind(&c.region)
            .bind(&c.language)
            .bind(&c.wording)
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
        sqlx::query("INSERT INTO meeting_typed_notes (id, meeting_id, t, text, created_at) VALUES (?, ?, ?, ?, ?)")
            .bind(Uuid::new_v4().to_string())
            .bind(meeting_id)
            .bind(NOTE_AFTERWARDS)
            .bind(text)
            .bind(Utc::now())
            .execute(pool)
            .await?;
        Ok(TypedNote { t: NOTE_AFTERWARDS, text: text.to_string() })
    }

    pub async fn load(pool: &SqlitePool, meeting_id: &str) -> Result<RecordingExtras, SqlxError> {
        let consent = sqlx::query_as::<_, ConsentRecord>(
            "SELECT announced_at, region, language, wording FROM meeting_consent WHERE meeting_id = ?",
        )
        .bind(meeting_id)
        .fetch_optional(pool)
        .await?;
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
            }),
            markers: vec![Marker { t: 1274.0 }, Marker { t: 1293.5 }],
            gaps: vec![Gap { t: 1280.0, duration: 100.0, reason: "call".into() }],
            notes: vec![
                TypedNote { t: 252.0, text: "Bergman price — decide today".into() },
                TypedNote { t: 300.0, text: "   ".into() },
            ],
        }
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
}
