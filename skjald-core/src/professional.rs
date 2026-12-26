//! Professional use: the switch in Settings (off by default), and the two things it adds to a meeting, a
//! "Person or case" to file it under and a Draft or Reviewed mark. Nothing here changes a meeting
//! while the switch is off, and nothing here leaves the device: the subject and the mark are local
//! columns that are not in the sync document and are not sent to Skjald Cloud.

use chrono::Utc;
use serde::Serialize;
use sqlx::SqlitePool;

use crate::settings::kv::{get_setting, set_setting};

const SETTING_KEY: &str = "professional_use";
/// A person or case name is a label, not a note. Longer text is cut here.
pub const SUBJECT_MAX_CHARS: usize = 120;

pub async fn is_enabled(pool: &SqlitePool) -> bool {
    get_setting(pool, SETTING_KEY).await.as_deref() == Some("1")
}

pub async fn set_enabled(pool: &SqlitePool, on: bool) -> Result<(), String> {
    set_setting(pool, SETTING_KEY, if on { "1" } else { "0" })
        .await
        .map_err(|e| format!("Failed to save the setting: {}", e))
}

/// What a meeting is filed under and whether it has been read through.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Filing {
    pub subject: Option<String>,
    /// RFC3339, or `None` while the write-up is still a draft.
    pub reviewed_at: Option<String>,
}

/// Trims, drops an empty value, and cuts to [`SUBJECT_MAX_CHARS`] characters.
pub fn clean_subject(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(
        trimmed
            .chars()
            .take(SUBJECT_MAX_CHARS)
            .collect::<String>()
            .trim_end()
            .to_string(),
    )
}

pub async fn filing(pool: &SqlitePool, meeting_id: &str) -> Result<Filing, String> {
    let row: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT subject, reviewed_at FROM meetings WHERE id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("Failed to load the meeting: {}", e))?;
    let (subject, reviewed_at) = row.ok_or_else(|| "Session not found".to_string())?;
    Ok(Filing {
        subject,
        reviewed_at,
    })
}

/// True when Professional use is on and the write-up has not been marked Reviewed: Send asks once before it goes.
pub async fn needs_review(pool: &SqlitePool, meeting_id: &str) -> bool {
    is_enabled(pool).await
        && filing(pool, meeting_id)
            .await
            .map(|f| f.reviewed_at.is_none())
            .unwrap_or(false)
}

/// "Reviewed 13 December 2026 14:02" in local time, from the stored RFC3339 time.
fn reviewed_text(at: &str) -> String {
    let when = chrono::DateTime::parse_from_rfc3339(at)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%-d %B %Y %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| at.to_string());
    format!("Reviewed {}", when)
}

/// The lines a PDF, Word, Markdown, email or Copy export adds under the title: the person or case, and
/// whether the write-up was reviewed. Empty while Professional use is off, so an export is then exactly
/// what it was before. A meeting that was never marked Reviewed says "Draft".
pub async fn export_lines(pool: &SqlitePool, meeting_id: &str) -> Vec<String> {
    if !is_enabled(pool).await {
        return Vec::new();
    }
    let Ok(f) = filing(pool, meeting_id).await else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(subject) = f.subject {
        out.push(format!("Person or case: {}", subject));
    }
    out.push(
        f.reviewed_at
            .as_deref()
            .map(reviewed_text)
            .unwrap_or_else(|| "Draft".to_string()),
    );
    out
}

/// Files the meeting under `subject`; `None` or blank clears it. Returns what was stored.
pub async fn set_subject(
    pool: &SqlitePool,
    meeting_id: &str,
    subject: Option<&str>,
) -> Result<Option<String>, String> {
    let cleaned = subject.and_then(clean_subject);
    let done = sqlx::query("UPDATE meetings SET subject = ?, updated_at = ? WHERE id = ?")
        .bind(cleaned.as_deref())
        .bind(Utc::now())
        .bind(meeting_id)
        .execute(pool)
        .await
        .map_err(|e| format!("Failed to save the person or case: {}", e))?;
    if done.rows_affected() == 0 {
        return Err("Session not found".to_string());
    }
    Ok(cleaned)
}

/// Marks the write-up Reviewed (now) or back to Draft. Returns the stored time.
pub async fn set_reviewed(
    pool: &SqlitePool,
    meeting_id: &str,
    reviewed: bool,
) -> Result<Option<String>, String> {
    let at = reviewed.then(|| Utc::now().to_rfc3339());
    let done = sqlx::query("UPDATE meetings SET reviewed_at = ?, updated_at = ? WHERE id = ?")
        .bind(at.as_deref())
        .bind(Utc::now())
        .bind(meeting_id)
        .execute(pool)
        .await
        .map_err(|e| format!("Failed to save the review mark: {}", e))?;
    if done.rows_affected() == 0 {
        return Err("Session not found".to_string());
    }
    Ok(at)
}

/// Marks the meeting sensitive, or takes the mark off. Returns what was stored. The mark is stored whatever the
/// Professional use switch says; it only has an effect (in the timeline and the session view) while the switch is on.
pub async fn set_sensitive(pool: &SqlitePool, meeting_id: &str, sensitive: bool) -> Result<bool, String> {
    let done = sqlx::query("UPDATE meetings SET sensitive = ?, updated_at = ? WHERE id = ?")
        .bind(sensitive)
        .bind(Utc::now())
        .bind(meeting_id)
        .execute(pool)
        .await
        .map_err(|e| format!("Failed to save the sensitive mark: {}", e))?;
    if done.rows_affected() == 0 {
        return Err("Session not found".to_string());
    }
    Ok(sensitive)
}

/// Puts the meeting back to Draft after its write-up was replaced by a new one, so an export or Send never
/// says Reviewed on text nobody has read. Does nothing for a meeting that is already a Draft.
pub async fn clear_reviewed(pool: &SqlitePool, meeting_id: &str) -> Result<(), String> {
    sqlx::query(
        "UPDATE meetings SET reviewed_at = NULL, updated_at = ? WHERE id = ? AND reviewed_at IS NOT NULL",
    )
    .bind(Utc::now())
    .bind(meeting_id)
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(|e| format!("Failed to reset the review mark: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    async fn meeting(pool: &SqlitePool, id: &str) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, 'Kickoff', '2026-12-01T10:00:00+00:00', '2026-12-01T10:00:00+00:00')")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn the_switch_is_off_until_it_is_turned_on() {
        let pool = test_pool().await;
        assert!(!is_enabled(&pool).await);
        set_enabled(&pool, true).await.unwrap();
        assert!(is_enabled(&pool).await);
        set_enabled(&pool, false).await.unwrap();
        assert!(!is_enabled(&pool).await);
    }

    #[tokio::test]
    async fn a_new_meeting_is_unfiled_and_a_draft() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        assert_eq!(filing(&pool, "m1").await.unwrap(), Filing::default());
    }

    #[tokio::test]
    async fn a_subject_is_stored_trimmed_and_can_be_cleared() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        assert_eq!(
            set_subject(&pool, "m1", Some("  Case 2026-114  "))
                .await
                .unwrap()
                .as_deref(),
            Some("Case 2026-114")
        );
        assert_eq!(
            filing(&pool, "m1").await.unwrap().subject.as_deref(),
            Some("Case 2026-114")
        );
        assert_eq!(set_subject(&pool, "m1", Some("   ")).await.unwrap(), None);
        assert_eq!(filing(&pool, "m1").await.unwrap().subject, None);
        set_subject(&pool, "m1", Some("A")).await.unwrap();
        assert_eq!(set_subject(&pool, "m1", None).await.unwrap(), None);
        assert_eq!(filing(&pool, "m1").await.unwrap().subject, None);
    }

    #[test]
    fn a_long_subject_is_cut() {
        let long = "x".repeat(SUBJECT_MAX_CHARS + 50);
        assert_eq!(
            clean_subject(&long).unwrap().chars().count(),
            SUBJECT_MAX_CHARS
        );
    }

    #[tokio::test]
    async fn reviewed_is_set_and_taken_back() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        let at = set_reviewed(&pool, "m1", true).await.unwrap();
        assert!(at.is_some());
        assert_eq!(filing(&pool, "m1").await.unwrap().reviewed_at, at);
        assert_eq!(set_reviewed(&pool, "m1", false).await.unwrap(), None);
        assert_eq!(filing(&pool, "m1").await.unwrap().reviewed_at, None);
    }

    #[tokio::test]
    async fn a_new_write_up_puts_a_reviewed_meeting_back_to_draft() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        meeting(&pool, "m2").await;
        set_subject(&pool, "m1", Some("Case 2026-114")).await.unwrap();
        set_reviewed(&pool, "m1", true).await.unwrap();
        set_reviewed(&pool, "m2", true).await.unwrap();
        clear_reviewed(&pool, "m1").await.unwrap();
        let m1 = filing(&pool, "m1").await.unwrap();
        assert_eq!(m1.reviewed_at, None, "back to Draft");
        assert_eq!(m1.subject.as_deref(), Some("Case 2026-114"), "person or case kept");
        assert!(
            filing(&pool, "m2").await.unwrap().reviewed_at.is_some(),
            "another meeting is untouched"
        );
        clear_reviewed(&pool, "m1").await.unwrap();
        clear_reviewed(&pool, "nope").await.unwrap();
    }

    #[tokio::test]
    async fn send_asks_only_while_on_and_still_a_draft() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        assert!(!needs_review(&pool, "m1").await, "off: never asks");
        set_enabled(&pool, true).await.unwrap();
        assert!(needs_review(&pool, "m1").await, "on and draft: asks");
        set_reviewed(&pool, "m1", true).await.unwrap();
        assert!(!needs_review(&pool, "m1").await, "reviewed: does not ask");
        assert!(
            !needs_review(&pool, "nope").await,
            "unknown meeting: does not block a send"
        );
    }

    #[tokio::test]
    async fn exports_say_nothing_while_the_switch_is_off() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        set_subject(&pool, "m1", Some("Case 114")).await.unwrap();
        assert!(export_lines(&pool, "m1").await.is_empty());
    }

    #[tokio::test]
    async fn exports_name_the_case_and_say_draft_or_reviewed_when_on() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        set_enabled(&pool, true).await.unwrap();
        assert_eq!(export_lines(&pool, "m1").await, vec!["Draft".to_string()]);
        set_subject(&pool, "m1", Some("Case 114")).await.unwrap();
        assert_eq!(
            export_lines(&pool, "m1").await,
            vec!["Person or case: Case 114".to_string(), "Draft".to_string()]
        );
        set_reviewed(&pool, "m1", true).await.unwrap();
        let lines = export_lines(&pool, "m1").await;
        assert_eq!(lines[0], "Person or case: Case 114");
        assert!(lines[1].starts_with("Reviewed "), "{lines:?}");
    }

    #[tokio::test]
    async fn markdown_and_copy_carry_the_filing_only_when_on() {
        use crate::sharing::export::{load_doc, markdown, Include};
        let all = Include {
            outcome: true,
            transcript: true,
            speakers: true,
            recording: false,
        };
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        set_subject(&pool, "m1", Some("Case 114")).await.unwrap();
        let before = markdown(&load_doc(&pool, "m1", all).await.unwrap(), all);
        let copy_before = crate::sharing::destinations::outcome_copy_text(&pool, "m1")
            .await
            .unwrap();
        assert!(!before.contains("Case 114") && !copy_before.contains("Case 114"));
        set_enabled(&pool, true).await.unwrap();
        let after = markdown(&load_doc(&pool, "m1", all).await.unwrap(), all);
        let copy_after = crate::sharing::destinations::outcome_copy_text(&pool, "m1")
            .await
            .unwrap();
        assert!(
            after.contains("Person or case: Case 114") && after.contains("Draft"),
            "{after}"
        );
        assert!(
            copy_after.contains("Person or case: Case 114") && copy_after.contains("Draft"),
            "{copy_after}"
        );
    }

    #[tokio::test]
    async fn the_timeline_shows_subject_and_mark_only_when_on() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        set_subject(&pool, "m1", Some("Case 114")).await.unwrap();
        set_reviewed(&pool, "m1", true).await.unwrap();
        let off = crate::timeline::load_timeline_for(&pool, Some("m1"))
            .await
            .unwrap();
        assert_eq!(
            (off[0].subject.clone(), off[0].reviewed_at.clone()),
            (None, None)
        );
        set_enabled(&pool, true).await.unwrap();
        let on = crate::timeline::load_timeline_for(&pool, Some("m1"))
            .await
            .unwrap();
        assert_eq!(on[0].subject.as_deref(), Some("Case 114"));
        assert!(on[0].reviewed_at.is_some());
    }

    #[tokio::test]
    async fn a_meeting_is_not_sensitive_until_marked() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        meeting(&pool, "m2").await;
        set_enabled(&pool, true).await.unwrap();
        let t = crate::timeline::load_timeline_for(&pool, Some("m1")).await.unwrap();
        assert!(!t[0].sensitive, "a new meeting is not sensitive");
        assert!(set_sensitive(&pool, "m1", true).await.unwrap());
        let m1 = crate::timeline::load_timeline_for(&pool, Some("m1")).await.unwrap();
        let m2 = crate::timeline::load_timeline_for(&pool, Some("m2")).await.unwrap();
        assert!(m1[0].sensitive);
        assert!(!m2[0].sensitive, "another meeting is untouched");
        assert!(!set_sensitive(&pool, "m1", false).await.unwrap());
        let again = crate::timeline::load_timeline_for(&pool, Some("m1")).await.unwrap();
        assert!(!again[0].sensitive, "the mark can be taken off");
    }

    #[tokio::test]
    async fn the_sensitive_mark_has_no_effect_while_the_switch_is_off() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        set_sensitive(&pool, "m1", true).await.unwrap();
        let off = crate::timeline::load_timeline_for(&pool, Some("m1")).await.unwrap();
        assert!(!off[0].sensitive, "off: nothing is hidden");
        set_enabled(&pool, true).await.unwrap();
        let on = crate::timeline::load_timeline_for(&pool, Some("m1")).await.unwrap();
        assert!(on[0].sensitive, "the mark was kept and shows again when the switch is on");
    }

    #[tokio::test]
    async fn an_unknown_meeting_is_an_error() {
        let pool = test_pool().await;
        assert!(set_sensitive(&pool, "nope", true).await.is_err());
        assert!(set_subject(&pool, "nope", Some("x")).await.is_err());
        assert!(set_reviewed(&pool, "nope", true).await.is_err());
        assert!(filing(&pool, "nope").await.is_err());
    }
}
