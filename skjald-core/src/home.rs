//! Home: search across every session's transcript. Owned by the "home" workstream.
//!
//! The list itself is `timeline`; this is the inline search field's results.

use serde::Serialize;
use sqlx::SqlitePool;

/// One matching moment: a transcript line (corrections applied) in a session.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Moment {
    pub meeting_id: String,
    pub title: String,
    pub started_at: String,
    pub line_id: String,
    pub t: Option<f64>,
    pub text: String,
    pub speaker: Option<String>,
    pub tag: Option<String>,
}

#[derive(sqlx::FromRow)]
struct MomentRow {
    meeting_id: String,
    title: String,
    created_at: chrono::DateTime<chrono::Utc>,
    started_at: Option<String>,
    tag: Option<String>,
    line_id: String,
    t: Option<f64>,
    text: String,
    speaker: Option<String>,
}

/// Search moments. Matching is by words, case-insensitive, on the corrected
/// text; `speaker` / `tag` narrow to a person or tag; `from`/`to` (RFC3339)
/// bound the session start. Newest sessions first, at most `limit` moments.
pub async fn search_moments(
    pool: &SqlitePool,
    query: &str,
    speaker: Option<&str>,
    tag: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
    limit: usize,
) -> Result<Vec<Moment>, sqlx::Error> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(vec![]);
    }
    let like = format!("%{}%", query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let rows = sqlx::query_as::<_, MomentRow>(
        "SELECT m.id AS meeting_id, m.title, m.created_at, m.started_at, m.tag,
                t.id AS line_id, t.audio_start_time AS t,
                COALESCE(e.text, t.transcript) AS text,
                s.display_name AS speaker
         FROM transcripts t
         JOIN meetings m ON m.id = t.meeting_id
         LEFT JOIN transcript_edits e ON e.line_id = t.id AND e.meeting_id = t.meeting_id
         LEFT JOIN speakers s ON s.id = COALESCE(e.speaker_id, t.speaker_id)
         WHERE COALESCE(e.text, t.transcript) LIKE ? ESCAPE '\\'
           AND (?2 IS NULL OR s.display_name = ?2 COLLATE NOCASE)
           AND (?3 IS NULL OR m.tag = ?3 COLLATE NOCASE)",
    )
    .bind(&like)
    .bind(speaker)
    .bind(tag)
    .fetch_all(pool)
    .await?;
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&chrono::Utc));
    let (from, to) = (from.and_then(parse), to.and_then(parse));
    let mut moments: Vec<(chrono::DateTime<chrono::Utc>, Moment)> = rows
        .into_iter()
        .filter_map(|r| {
            let start = r.started_at.as_deref().and_then(parse).unwrap_or(r.created_at);
            if from.map(|f| start < f).unwrap_or(false) || to.map(|t| start >= t).unwrap_or(false) {
                return None;
            }
            Some((
                start,
                Moment {
                    meeting_id: r.meeting_id,
                    title: r.title,
                    started_at: start.to_rfc3339(),
                    line_id: r.line_id,
                    t: r.t,
                    text: r.text,
                    speaker: r.speaker,
                    tag: r.tag,
                },
            ))
        })
        .collect();
    moments.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.t.partial_cmp(&b.1.t).unwrap_or(std::cmp::Ordering::Equal)));
    Ok(moments.into_iter().take(limit).map(|(_, m)| m).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::tag::TagsRepository;
    use crate::test_support::test_pool;
    use chrono::Utc;

    async fn meeting(pool: &SqlitePool, id: &str, started: &str) {
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, started_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(format!("Meeting {id}"))
        .bind(Utc::now())
        .bind(Utc::now())
        .bind(started)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn moments_match_corrected_text_and_filters() {
        let pool = test_pool().await;
        meeting(&pool, "m1", "2026-07-28T14:02:00+00:00").await;
        meeting(&pool, "m2", "2026-06-12T13:00:00+00:00").await;
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('s1', 'Mette', ?, ?)")
            .bind(Utc::now()).bind(Utc::now()).execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, speaker_id) VALUES
             ('a', 'm1', 'Move the launch to the 12th', 't', 1274, 's1'),
             ('b', 'm2', 'launch plan', 't', 10, NULL),
             ('c', 'm1', 'Lunch?', 't', 20, NULL)",
        )
        .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO transcript_edits (meeting_id, line_id, text, speaker_id, created_at) VALUES ('m1', 'c', 'Launch lunch', NULL, ?)")
            .bind(Utc::now().to_rfc3339()).execute(&pool).await.unwrap();
        TagsRepository::set_meeting_tag(&pool, "m2", Some("Roadmap")).await.unwrap();

        let all = search_moments(&pool, "LAUNCH", None, None, None, None, 10).await.unwrap();
        assert_eq!(all.iter().map(|m| m.line_id.as_str()).collect::<Vec<_>>(), vec!["c", "a", "b"]);

        let mette = search_moments(&pool, "launch", Some("mette"), None, None, None, 10).await.unwrap();
        assert_eq!(mette.len(), 1);
        assert_eq!(mette[0].speaker.as_deref(), Some("Mette"));

        let tagged = search_moments(&pool, "launch", None, Some("roadmap"), None, None, 10).await.unwrap();
        assert_eq!(tagged.iter().map(|m| m.line_id.as_str()).collect::<Vec<_>>(), vec!["b"]);

        let july = search_moments(&pool, "launch", None, None, Some("2026-07-01T00:00:00Z"), Some("2026-08-01T00:00:00Z"), 10)
            .await
            .unwrap();
        assert_eq!(july.len(), 2);

        assert!(search_moments(&pool, "  ", None, None, None, None, 10).await.unwrap().is_empty());
        assert!(search_moments(&pool, "100%", None, None, None, None, 10).await.unwrap().is_empty());
    }
}
