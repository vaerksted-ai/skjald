//! The voices across every session, as Settings lists them (bulk naming, and "who asked" in
//! "Someone asked to be removed"). The per-session speakers screen is the session workstream's; these
//! are the same queries the Tauri app's `api_list_voices` and `api_name_voice` run.

use serde::Serialize;
use sqlx::SqlitePool;

/// The device owner's own voice; never listed here and never renamed.
pub const ME_SPEAKER_ID: &str = "speaker-me";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// False while the name is still diarization's placeholder ("Speaker 2").
    pub named: bool,
    pub lines: i64,
    /// Share of all talk time (0..1).
    pub share: f64,
    /// Sessions the voice appears in.
    pub sessions: i64,
}

/// Diarization names new voices "Speaker 1", "Speaker 2", …
pub fn is_placeholder_name(name: &str) -> bool {
    let name = name.trim();
    name.strip_prefix("Speaker ")
        .map(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase()))
        .unwrap_or(false)
}

/// Every voice across sessions, most talk first.
pub async fn list_voices(pool: &SqlitePool) -> Result<Vec<Voice>, String> {
    let rows: Vec<(String, String, i64, f64, i64)> = sqlx::query_as(
        "SELECT s.id, s.display_name, COUNT(t.id),
                COALESCE(SUM(COALESCE(t.audio_end_time - t.audio_start_time, t.duration, 0)), 0),
                COUNT(DISTINCT t.meeting_id)
         FROM speakers s JOIN transcripts t ON t.speaker_id = s.id
         WHERE s.id != ?1
         GROUP BY s.id ORDER BY 4 DESC",
    )
    .bind(ME_SPEAKER_ID)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("Failed to load speakers: {}", e))?;
    let total: f64 = rows.iter().map(|r| r.3.max(0.0)).sum();
    Ok(rows
        .into_iter()
        .map(|(id, name, lines, talk, sessions)| Voice {
            named: !is_placeholder_name(&name),
            id,
            name,
            lines,
            share: if total > 0.0 { talk.max(0.0) / total } else { 0.0 },
            sessions,
        })
        .collect())
}

/// Names a voice everywhere it appears. An empty name clears it back to a placeholder ("Speaker 3").
pub async fn name_voice(pool: &SqlitePool, speaker_id: &str, name: &str) -> Result<String, String> {
    if speaker_id == ME_SPEAKER_ID {
        return Err("The \"Me\" voice keeps its name".to_string());
    }
    let name = match name.trim() {
        "" => {
            let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speakers WHERE id != ?")
                .bind(ME_SPEAKER_ID)
                .fetch_one(pool)
                .await
                .map_err(|e| e.to_string())?;
            format!("Speaker {}", n)
        }
        name => name.to_string(),
    };
    let failed = |e: sqlx::Error| format!("Failed to name the speaker: {}", e);
    let mut tx = pool.begin().await.map_err(failed)?;
    sqlx::query("UPDATE speakers SET display_name = ?, updated_at = ? WHERE id = ?")
        .bind(&name)
        .bind(chrono::Utc::now())
        .bind(speaker_id)
        .execute(&mut *tx)
        .await
        .map_err(failed)?;
    // Dormant: nothing is recorded unless sync is on (the name travels inside the lines).
    crate::sync::journal::record_speaker_renamed(&mut tx, speaker_id).await.map_err(failed)?;
    tx.commit().await.map_err(failed)?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[test]
    fn placeholders_are_recognised() {
        assert!(is_placeholder_name("Speaker 2"));
        assert!(is_placeholder_name(" Speaker A "));
        assert!(!is_placeholder_name("Mette"));
        assert!(!is_placeholder_name("Speaker"));
        assert!(!is_placeholder_name("Speaker Jonas"));
    }

    #[tokio::test]
    async fn voices_are_ranked_by_talk_time_named_and_cleared() {
        let pool = test_pool().await;
        for id in ["m1", "m2"] {
            sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, 'x', 'now', 'now')")
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        // The owner's own voice ("speaker-me") is seeded by a migration.
        for (id, name) in [("s1", "Mette"), ("s2", "Speaker 2")] {
            sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES (?, ?, 'now', 'now')")
                .bind(id)
                .bind(name)
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, speaker_id) VALUES
             ('a', 'm1', 'x', 't', 0, 30, 's1'), ('b', 'm1', 'y', 't', 30, 40, 's2'), ('c', 'm2', 'z', 't', 0, 5, 's2'),
             ('d', 'm2', 'me', 't', 5, 9, 'speaker-me')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let all = list_voices(&pool).await.unwrap();
        assert_eq!(all.len(), 2, "the owner's own voice is not listed");
        assert_eq!(all[0].name, "Mette");
        assert!(all[0].named && !all[1].named);
        assert_eq!((all[1].lines, all[1].sessions), (2, 2));

        assert_eq!(name_voice(&pool, "s2", "Jonas").await.unwrap(), "Jonas");
        assert!(list_voices(&pool).await.unwrap().iter().all(|v| v.named));
        // An empty name goes back to a placeholder.
        let cleared = name_voice(&pool, "s1", "  ").await.unwrap();
        assert!(is_placeholder_name(&cleared), "{cleared}");
        assert!(name_voice(&pool, ME_SPEAKER_ID, "Someone").await.is_err());
    }
}
