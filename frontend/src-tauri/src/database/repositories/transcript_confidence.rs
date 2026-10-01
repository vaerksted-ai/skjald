//! What the transcription engine knew about each stored line (see
//! `audio::transcription::confidence`). Read separately from `Transcript` so the row model
//! that many callers build does not grow, and so a NULL stays a NULL.

use crate::audio::transcription::confidence::{is_low_confidence, range_matches};
use sqlx::SqlitePool;
use std::collections::HashMap;

/// The confidence columns of one `transcripts` row. Every field is NULL for rows from
/// before the columns existed, for imported text, and for engines that give none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoredConfidence {
    pub confidence: Option<f32>,
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<i64>,
    pub uncertain_end: Option<i64>,
}

type Row = (String, Option<f64>, Option<String>, Option<i64>, Option<i64>);

fn from_row((id, confidence, word, start, end): Row) -> (String, StoredConfidence) {
    (
        id,
        StoredConfidence {
            confidence: confidence.map(|c| c as f32),
            uncertain_word: word,
            uncertain_start: start,
            uncertain_end: end,
        },
    )
}

/// Every line of a meeting that has a confidence or an uncertain word, by line id.
pub async fn for_meeting(pool: &SqlitePool, meeting_id: &str) -> Result<HashMap<String, StoredConfidence>, sqlx::Error> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, confidence, uncertain_word, uncertain_start, uncertain_end FROM transcripts
         WHERE meeting_id = ? AND (confidence IS NOT NULL OR uncertain_word IS NOT NULL)",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(from_row).collect())
}

/// One line's columns, or None when the line does not exist in that meeting.
pub async fn for_line(pool: &SqlitePool, meeting_id: &str, line_id: &str) -> Result<Option<StoredConfidence>, sqlx::Error> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT id, confidence, uncertain_word, uncertain_start, uncertain_end FROM transcripts
         WHERE meeting_id = ? AND id = ?",
    )
    .bind(meeting_id)
    .bind(line_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(from_row).map(|(_, stored)| stored))
}

/// What a session line reports about the engine's confidence.
#[derive(Debug, Clone, PartialEq)]
pub struct LineView {
    pub confidence: Option<f32>,
    pub low_confidence: bool,
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
}

/// The confidence fields of a session line.
///
/// A corrected line (`edited`: it has an overlay row) is never "low confidence" - the user
/// has looked at it - but keeps the engine's original `confidence`. The uncertain word is
/// only reported when the line still reads as the engine wrote it and the word still
/// stands where the engine put it, so a stale range is never highlighted.
pub fn line_view(stored: Option<&StoredConfidence>, original_text: &str, shown_text: &str, edited: bool) -> LineView {
    let Some(stored) = stored else {
        return LineView { confidence: None, low_confidence: false, uncertain_word: None, uncertain_start: None, uncertain_end: None };
    };
    let confidence = stored.confidence.filter(|c| c.is_finite()).map(|c| c.clamp(0.0, 1.0));
    let (uncertain_word, uncertain_start, uncertain_end) = match (&stored.uncertain_word, stored.uncertain_start, stored.uncertain_end) {
        (Some(word), Some(start), Some(end))
            if original_text == shown_text
                && start >= 0
                && end > start
                && range_matches(shown_text, word, start as usize, end as usize) =>
        {
            (Some(word.clone()), Some(start as u32), Some(end as u32))
        }
        _ => (None, None, None),
    };
    LineView {
        confidence,
        low_confidence: !edited && is_low_confidence(confidence),
        uncertain_word,
        uncertain_start,
        uncertain_end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use chrono::Utc;

    fn stored(confidence: Option<f32>) -> StoredConfidence {
        StoredConfidence {
            confidence,
            uncertain_word: Some("Bergmann".into()),
            uncertain_start: Some(4),
            uncertain_end: Some(12),
        }
    }

    #[test]
    fn no_stored_confidence_means_nothing_is_claimed() {
        let view = line_view(None, "met Bergmann", "met Bergmann", false);
        assert_eq!(view.confidence, None);
        assert!(!view.low_confidence);
        assert_eq!(view.uncertain_word, None);
    }

    #[test]
    fn a_low_confidence_line_is_flagged_with_its_word() {
        let view = line_view(Some(&stored(Some(0.41))), "met Bergmann", "met Bergmann", false);
        assert_eq!(view.confidence, Some(0.41));
        assert!(view.low_confidence);
        assert_eq!(view.uncertain_word.as_deref(), Some("Bergmann"));
        assert_eq!((view.uncertain_start, view.uncertain_end), (Some(4), Some(12)));
    }

    #[test]
    fn a_confident_line_is_not_flagged() {
        assert!(!line_view(Some(&stored(Some(0.9))), "met Bergmann", "met Bergmann", false).low_confidence);
    }

    #[test]
    fn a_corrected_line_keeps_its_confidence_but_is_never_low() {
        let view = line_view(Some(&stored(Some(0.41))), "met Bergmann", "met Bergman & Co", true);
        assert_eq!(view.confidence, Some(0.41));
        assert!(!view.low_confidence);
        // The text changed, so the old range is not shown.
        assert_eq!(view.uncertain_word, None);
    }

    #[test]
    fn a_speaker_only_correction_keeps_the_word_but_not_the_flag() {
        let view = line_view(Some(&stored(Some(0.41))), "met Bergmann", "met Bergmann", true);
        assert!(!view.low_confidence);
        assert_eq!(view.uncertain_word.as_deref(), Some("Bergmann"));
    }

    #[test]
    fn a_missing_confidence_is_never_low_even_with_a_word() {
        let view = line_view(Some(&stored(None)), "met Bergmann", "met Bergmann", false);
        assert_eq!(view.confidence, None);
        assert!(!view.low_confidence);
    }

    #[test]
    fn a_range_that_no_longer_matches_is_dropped() {
        let mut s = stored(Some(0.3));
        s.uncertain_start = Some(3);
        s.uncertain_end = Some(11);
        let view = line_view(Some(&s), "met Bergmann", "met Bergmann", false);
        assert_eq!(view.uncertain_word, None);
        assert!(view.low_confidence);
    }

    #[test]
    fn a_nonsense_confidence_is_treated_as_missing_or_clamped() {
        assert_eq!(line_view(Some(&stored(Some(f32::NAN))), "a", "a", false).confidence, None);
        assert_eq!(line_view(Some(&stored(Some(1.7))), "a", "a", false).confidence, Some(1.0));
    }

    #[tokio::test]
    async fn stored_rows_read_back_and_old_rows_are_null() {
        let pool = test_pool().await;
        let now = Utc::now();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'T', ?, ?)")
            .bind(now)
            .bind(now)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, confidence, uncertain_word, uncertain_start, uncertain_end)
             VALUES ('a', 'm1', 'met Bergmann', 't', 1.0, 0.41, 'Bergmann', 4, 12)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time) VALUES ('old', 'm1', 'hello', 't', 2.0)")
            .execute(&pool)
            .await
            .unwrap();

        let all = for_meeting(&pool, "m1").await.unwrap();
        assert_eq!(all.len(), 1, "a row from before the column has nothing to report");
        assert!((all["a"].confidence.unwrap() - 0.41).abs() < 1e-6);
        assert_eq!(for_line(&pool, "m1", "old").await.unwrap(), Some(StoredConfidence::default()));
        assert_eq!(for_line(&pool, "m1", "nope").await.unwrap(), None);
        assert_eq!(for_line(&pool, "other", "a").await.unwrap(), None);
    }
}
