//! Renders and writes `meeting.md` (metadata + transcript + summary/notes) into a
//! meeting's folder, mirroring `metadata.json`/`transcripts.json` as a human-readable
//! export kept in sync with the database rather than as a source of truth itself.

use crate::database::models::Transcript;
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::summary::SummaryProcessesRepository;
use anyhow::{Context, Result};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use tracing::error;

const MARKDOWN_FILE: &str = "meeting.md";
const MARKDOWN_TEMP_FILE_PREFIX: &str = ".meeting.md.";

/// Regenerates `meeting.md` from current DB state. Best-effort: failures (including
/// meetings with no `folder_path`, e.g. ones created via the local REST API) are
/// logged, not propagated, since this file is a convenience export alongside the
/// database, not the source of truth.
pub async fn regenerate_meeting_markdown(pool: &SqlitePool, meeting_id: &str) {
    if let Err(e) = try_regenerate(pool, meeting_id).await {
        error!("Failed to regenerate meeting.md for {}: {}", meeting_id, e);
    }
}

/// Keeps `metadata.json`'s `meeting_name` in step with a renamed meeting. Best-effort like
/// `meeting.md`: a folder without the file (or without a `folder_path`) is left alone.
pub async fn sync_metadata_title(pool: &SqlitePool, meeting_id: &str, title: &str) {
    if let Err(e) = try_sync_metadata_title(pool, meeting_id, title).await {
        error!("Failed to update metadata.json title for {}: {}", meeting_id, e);
    }
}

/// `metadata.json` with the calendar event the take was started for (`calendar_event_id`,
/// `calendar_source`, and `calendar_attendees` when there are any). Anything that is not a JSON object is returned unchanged.
pub(crate) fn with_calendar_event(
    mut value: serde_json::Value,
    link: &crate::database::repositories::recording_extras::CalendarEventLink,
) -> serde_json::Value {
    if let Some(object) = value.as_object_mut() {
        object.insert("calendar_event_id".into(), serde_json::Value::String(link.id.clone()));
        object.insert("calendar_source".into(), serde_json::Value::String(link.source.clone()));
        if !link.attendees.is_empty() {
            object.insert("calendar_attendees".into(), serde_json::json!(link.attendees));
        }
    }
    value
}

/// Writes the calendar event into the meeting folder's `metadata.json`. Best-effort like the
/// title sync: a folder without the file is left alone.
pub fn sync_metadata_calendar_event(
    folder_path: &str,
    link: &crate::database::repositories::recording_extras::CalendarEventLink,
) {
    let path = PathBuf::from(folder_path).join("metadata.json");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return;
    };
    let updated = with_calendar_event(value, link);
    let tmp = path.with_extension("json.tmp");
    let written = serde_json::to_string_pretty(&updated)
        .map_err(std::io::Error::other)
        .and_then(|text| std::fs::write(&tmp, text))
        .and_then(|_| std::fs::rename(&tmp, &path));
    if let Err(e) = written {
        error!("Failed to write the calendar event into {}: {}", path.display(), e);
    }
}

async fn try_sync_metadata_title(pool: &SqlitePool, meeting_id: &str, title: &str) -> Result<()> {
    let Some(meeting) = MeetingsRepository::get_meeting_metadata(pool, meeting_id).await? else {
        return Ok(());
    };
    let Some(folder_path) = meeting.folder_path.filter(|p| !p.trim().is_empty()) else {
        return Ok(());
    };
    let path = PathBuf::from(folder_path).join("metadata.json");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let mut value: serde_json::Value = serde_json::from_str(&raw).context("metadata.json is not valid JSON")?;
    let Some(object) = value.as_object_mut() else {
        return Ok(());
    };
    if !object.contains_key("meeting_name") {
        return Ok(());
    }
    object.insert("meeting_name".to_string(), serde_json::Value::String(title.to_string()));
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&value)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

async fn try_regenerate(pool: &SqlitePool, meeting_id: &str) -> Result<()> {
    let Some(meeting) = MeetingsRepository::get_meeting_metadata(pool, meeting_id).await? else {
        return Ok(());
    };
    let Some(folder_path) = meeting.folder_path.filter(|p| !p.trim().is_empty()) else {
        return Ok(());
    };
    let folder = PathBuf::from(folder_path);

    let transcripts = MeetingsRepository::get_all_meeting_transcripts(pool, meeting_id).await?;

    let summary_markdown =
        SummaryProcessesRepository::get_summary_data_for_meeting(pool, meeting_id)
            .await?
            .and_then(|process| process.result)
            .and_then(|result_json| extract_summary_markdown(&result_json));

    let content = render_markdown(
        &meeting.title,
        &meeting.created_at.0.to_rfc3339(),
        meeting_id,
        &transcripts,
        summary_markdown.as_deref(),
    );

    write_markdown_file(&folder, &content)
}

fn render_markdown(
    title: &str,
    created_at: &str,
    meeting_id: &str,
    transcripts: &[Transcript],
    summary_markdown: Option<&str>,
) -> String {
    let mut out = String::new();

    out.push_str(&format!("# {}\n\n", title));
    out.push_str(&format!("- **Date:** {}\n", created_at));
    out.push_str(&format!("- **Meeting ID:** {}\n\n", meeting_id));

    out.push_str("## Summary\n\n");
    match summary_markdown.map(str::trim).filter(|s| !s.is_empty()) {
        Some(md) => {
            out.push_str(md);
            out.push_str("\n\n");
        }
        None => out.push_str("_No summary yet._\n\n"),
    }

    out.push_str("## Transcript\n\n");
    if transcripts.is_empty() {
        out.push_str("_No transcript yet._\n");
    } else {
        for t in transcripts {
            out.push_str(&format!(
                "{} {}  \n",
                format_segment_label(t),
                t.transcript.trim()
            ));
        }
    }

    out
}

fn format_segment_label(t: &Transcript) -> String {
    match t.audio_start_time {
        Some(start) if start.is_finite() && start >= 0.0 => {
            let total_seconds = start.floor() as i64;
            format!("**[{:02}:{:02}]**", total_seconds / 60, total_seconds % 60)
        }
        _ => format!("**[{}]**", t.timestamp),
    }
}

/// Extracts renderable markdown from a `summary_processes.result` JSON blob.
/// Handles the current BlockNote-editor format (`{markdown, summary_json}`,
/// preferring the pre-rendered `markdown` field with a plain-text fallback over
/// the block JSON), and the legacy `{MeetingName, MeetingNotes: {sections}}` format
/// predating the BlockNote editor.
fn extract_summary_markdown(result_json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(result_json).ok()?;

    if let Some(markdown) = value.get("markdown").and_then(|v| v.as_str()) {
        if !markdown.trim().is_empty() {
            return Some(markdown.trim().to_string());
        }
    }

    if let Some(blocks) = value.get("summary_json") {
        if let Some(text) = blocknote_blocks_to_text(blocks) {
            return Some(text);
        }
    }

    if let Some(sections) = value
        .pointer("/MeetingNotes/sections")
        .and_then(|s| s.as_array())
    {
        let mut parts = Vec::new();
        for section in sections {
            let title = section.get("title").and_then(|t| t.as_str()).unwrap_or("");
            let body = section
                .get("blocks")
                .and_then(blocknote_blocks_to_text)
                .unwrap_or_default();
            let mut part = String::new();
            if !title.is_empty() {
                part.push_str(&format!("### {}\n\n", title));
            }
            part.push_str(&body);
            if !part.trim().is_empty() {
                parts.push(part);
            }
        }
        if !parts.is_empty() {
            return Some(parts.join("\n\n"));
        }
    }

    None
}

/// Best-effort plain-text flattening of BlockNote's block JSON tree, used only when
/// a save didn't include a pre-rendered `markdown` string alongside it.
fn blocknote_blocks_to_text(blocks: &serde_json::Value) -> Option<String> {
    let array = blocks.as_array()?;
    let mut lines = Vec::new();
    for block in array {
        collect_block_text(block, &mut lines);
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n\n"))
    }
}

fn collect_block_text(block: &serde_json::Value, lines: &mut Vec<String>) {
    let mut text = String::new();
    if let Some(content) = block.get("content").and_then(|c| c.as_array()) {
        for item in content {
            if let Some(t) = item.get("text").and_then(|t| t.as_str()) {
                text.push_str(t);
            }
        }
    }
    if !text.trim().is_empty() {
        lines.push(text);
    }
    if let Some(children) = block.get("children").and_then(|c| c.as_array()) {
        for child in children {
            collect_block_text(child, lines);
        }
    }
}

fn write_markdown_file(folder: &Path, content: &str) -> Result<()> {
    let final_path = folder.join(MARKDOWN_FILE);
    let temp_path = markdown_temp_path(folder);

    std::fs::write(&temp_path, content)
        .with_context(|| format!("Failed to write {}", temp_path.display()))?;
    std::fs::rename(&temp_path, &final_path).with_context(|| {
        format!(
            "Failed to replace {} with {}",
            final_path.display(),
            temp_path.display()
        )
    })?;

    Ok(())
}

fn markdown_temp_path(folder: &Path) -> PathBuf {
    folder.join(format!(
        "{}{}.tmp",
        MARKDOWN_TEMP_FILE_PREFIX,
        uuid::Uuid::new_v4()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn metadata_gets_the_calendar_event_and_keeps_the_rest() {
        let link = crate::database::repositories::recording_extras::CalendarEventLink::parse("evt-1", "google").unwrap();
        let updated = with_calendar_event(json!({ "meeting_name": "Standup" }), &link);
        assert_eq!(updated, json!({ "meeting_name": "Standup", "calendar_event_id": "evt-1", "calendar_source": "google" }));
        assert_eq!(with_calendar_event(json!([1]), &link), json!([1]));
        let with_people = link.with_attendees(&["Mette"]);
        assert_eq!(
            with_calendar_event(json!({}), &with_people),
            json!({ "calendar_event_id": "evt-1", "calendar_source": "google", "calendar_attendees": ["Mette"] })
        );
    }

    #[test]
    fn prefers_pre_rendered_markdown_field() {
        let value = json!({ "markdown": "Some **notes**", "summary_json": [] }).to_string();
        assert_eq!(
            extract_summary_markdown(&value),
            Some("Some **notes**".to_string())
        );
    }

    #[test]
    fn falls_back_to_blocknote_json_text_when_no_markdown_field() {
        let value = json!({
            "summary_json": [
                { "type": "paragraph", "content": [{ "type": "text", "text": "Hello world" }] }
            ]
        })
        .to_string();
        assert_eq!(
            extract_summary_markdown(&value),
            Some("Hello world".to_string())
        );
    }

    #[test]
    fn falls_back_to_legacy_sections_format() {
        let value = json!({
            "MeetingName": "Standup",
            "MeetingNotes": {
                "sections": [
                    {
                        "title": "Action Items",
                        "blocks": [
                            { "type": "paragraph", "content": [{ "type": "text", "text": "Ship it" }] }
                        ]
                    }
                ]
            }
        })
        .to_string();
        let rendered = extract_summary_markdown(&value).unwrap();
        assert!(rendered.contains("### Action Items"));
        assert!(rendered.contains("Ship it"));
    }

    #[test]
    fn write_markdown_file_is_atomic_and_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        write_markdown_file(dir.path(), "first").unwrap();
        write_markdown_file(dir.path(), "second").unwrap();

        let content = std::fs::read_to_string(dir.path().join(MARKDOWN_FILE)).unwrap();
        assert_eq!(content, "second");

        let leftover_temp_files = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(MARKDOWN_TEMP_FILE_PREFIX)
            })
            .count();
        assert_eq!(leftover_temp_files, 0);
    }

    #[test]
    fn render_markdown_includes_metadata_transcript_and_summary() {
        let transcripts = vec![Transcript {
            id: "t1".into(),
            meeting_id: "m1".into(),
            transcript: "Hello there".into(),
            timestamp: "2026-01-01T00:00:00Z".into(),
            summary: None,
            action_items: None,
            key_points: None,
            audio_start_time: Some(65.0),
            audio_end_time: Some(70.0),
            duration: Some(5.0),
            speaker_id: None,
        }];

        let rendered = render_markdown(
            "Design Review",
            "2026-01-01T00:00:00Z",
            "m1",
            &transcripts,
            Some("Some notes"),
        );

        assert!(rendered.contains("# Design Review"));
        assert!(rendered.contains("Some notes"));
        assert!(rendered.contains("[01:05]"));
        assert!(rendered.contains("Hello there"));
    }

    #[test]
    fn render_markdown_handles_no_summary_or_transcript() {
        let rendered = render_markdown("Empty Meeting", "2026-01-01T00:00:00Z", "m2", &[], None);
        assert!(rendered.contains("_No summary yet._"));
        assert!(rendered.contains("_No transcript yet._"));
    }

    #[tokio::test]
    async fn regenerate_meeting_markdown_writes_metadata_transcript_and_summary() {
        use crate::test_support::test_pool;

        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        let meeting_id = "meeting-md-1";

        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(meeting_id)
        .bind("Design Review")
        .bind(chrono::Utc::now())
        .bind(chrono::Utc::now())
        .bind(dir.path().to_string_lossy().to_string())
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind("t1")
        .bind(meeting_id)
        .bind("Hello there")
        .bind("00:00")
        .bind(0.0)
        .bind(1.0)
        .bind(1.0)
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES (?, 'completed', ?, ?, ?)",
        )
        .bind(meeting_id)
        .bind(chrono::Utc::now())
        .bind(chrono::Utc::now())
        .bind(json!({ "markdown": "My notes" }).to_string())
        .execute(&pool)
        .await
        .unwrap();

        regenerate_meeting_markdown(&pool, meeting_id).await;

        let written = std::fs::read_to_string(dir.path().join(MARKDOWN_FILE)).unwrap();
        assert!(written.contains("# Design Review"));
        assert!(written.contains("My notes"));
        assert!(written.contains("Hello there"));
    }

    #[tokio::test]
    async fn regenerate_meeting_markdown_is_noop_when_meeting_has_no_folder() {
        use crate::test_support::test_pool;

        let pool = test_pool().await;
        let meeting_id = "meeting-md-2";

        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES (?, ?, ?, ?, NULL)",
        )
        .bind(meeting_id)
        .bind("No Folder Meeting")
        .bind(chrono::Utc::now())
        .bind(chrono::Utc::now())
        .execute(&pool)
        .await
        .unwrap();

        // Must not panic even though there's nowhere to write.
        regenerate_meeting_markdown(&pool, meeting_id).await;
    }
}
