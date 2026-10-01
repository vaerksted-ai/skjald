//! The outcome payload: what a destination receives when a meeting's outcome
//! is sent, by tap ("Send to <destination>") or by the tag's rule.
//!
//! ```text
//! { session: {id, title, startedAt, duration, languages, tag},
//!   outcome: {summary, decisions[], actions[], notes[]},
//!   transcript?: [{t, speaker, text, edited}], consent?: {...},
//!   device: {model, appVersion}, sentAt }
//! ```
//!
//! Signed and delivered by the existing `delivery_worker` (HMAC over
//! `"{timestamp}.{body}"`, `X-Skjald-Signature: sha256=<hmac>`), with
//! `X-Skjald-Event` set to `outcome.created`, or `outcome.updated` when this
//! destination already has this meeting's outcome. The recording never travels.

use crate::database::models::{Webhook, WebhookDelivery};
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::speaker::SpeakersRepository;
use crate::database::repositories::summary::SummaryProcessesRepository;
use crate::database::repositories::transcript_edit::{apply_edits, TranscriptEditsRepository};
use crate::database::repositories::webhook::{OUTCOME_CREATED, OUTCOME_UPDATED};
use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
use crate::webhooks::delivery_worker;
use serde::Serialize;
use sqlx::SqlitePool;
use std::collections::HashMap;

/// The outcome as the summary model wrote it, split into its parts.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OutcomeContent {
    pub summary: String,
    pub decisions: Vec<String>,
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub model: String,
    pub app_version: String,
}

impl DeviceInfo {
    pub fn current(app_version: impl Into<String>) -> Self {
        Self {
            model: device_model(),
            app_version: app_version.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionPart {
    id: String,
    title: String,
    started_at: String,
    duration: f64,
    languages: Vec<String>,
    tag: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct OutcomePart {
    summary: String,
    decisions: Vec<String>,
    actions: Vec<String>,
    notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct TranscriptLinePart {
    t: f64,
    speaker: String,
    text: String,
    edited: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OutcomePayload {
    session: SessionPart,
    outcome: OutcomePart,
    #[serde(skip_serializing_if = "Option::is_none")]
    transcript: Option<Vec<TranscriptLinePart>>,
    /// Only when the destination allows it and the meeting has a record
    /// (imported audio has none).
    #[serde(skip_serializing_if = "Option::is_none")]
    consent: Option<crate::database::repositories::recording_extras::ConsentRecord>,
    device: DeviceInfo,
    sent_at: String,
}

/// Loads the written outcome for a meeting, or `None` if none exists yet.
///
/// Reads the stored result whatever the process status: a rewrite that is
/// running, failed or was cancelled keeps the previous result (summary
/// service), and that earlier outcome is still the one to show and send.
pub async fn load_outcome(pool: &SqlitePool, meeting_id: &str) -> Result<Option<OutcomeContent>, String> {
    let process = SummaryProcessesRepository::get_summary_data(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load outcome: {}", e))?;
    let markdown = process
        .and_then(|p| p.result)
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .and_then(|v| v.get("markdown").and_then(|m| m.as_str()).map(str::to_owned))
        .filter(|m| !m.trim().is_empty());
    Ok(markdown.map(|m| parse_outcome_markdown(&m)))
}

/// Builds the JSON body for one destination. The transcript is included only
/// when the destination allows it; corrected lines carry `edited: true`.
pub async fn build_outcome_payload(
    pool: &SqlitePool,
    meeting_id: &str,
    webhook: &Webhook,
    device: &DeviceInfo,
) -> Result<serde_json::Value, String> {
    let meeting = MeetingsRepository::get_meeting_metadata(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load meeting: {}", e))?
        .ok_or_else(|| "Meeting not found".to_string())?;
    let outcome = load_outcome(pool, meeting_id)
        .await?
        .ok_or_else(|| "This meeting has no outcome yet".to_string())?;
    let lines = MeetingsRepository::get_all_meeting_transcripts(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript: {}", e))?;

    let started_at = meeting
        .started_at
        .clone()
        .unwrap_or_else(|| meeting.created_at.0.to_rfc3339());
    let duration = recording_duration(
        meeting.started_at.as_deref(),
        meeting.ended_at.as_deref(),
        lines.iter().filter_map(|l| l.audio_end_time),
    );

    let transcript = if webhook.send_transcript() {
        let edits = TranscriptEditsRepository::list_for_meeting(pool, meeting_id)
            .await
            .map_err(|e| format!("Failed to load transcript corrections: {}", e))?;
        let resolved = apply_edits(&lines, &edits);
        let speaker_ids: Vec<String> = resolved
            .iter()
            .filter_map(|l| l.speaker_id.clone())
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        let names: HashMap<String, String> = SpeakersRepository::get_speakers_by_ids(pool, &speaker_ids)
            .await
            .map_err(|e| format!("Failed to load speakers: {}", e))?
            .into_iter()
            .map(|s| (s.id, s.display_name))
            .collect();
        let mut letters = SpeakerLetters::default();
        Some(
            resolved
                .into_iter()
                .map(|l| TranscriptLinePart {
                    t: l.t.unwrap_or(0.0),
                    speaker: match l.speaker_id.as_ref().and_then(|id| names.get(id)) {
                        Some(name) if !name.trim().is_empty() => name.clone(),
                        _ => letters.label(l.speaker_id.as_deref()),
                    },
                    text: l.text,
                    edited: l.edited,
                })
                .collect(),
        )
    } else {
        None
    };

    let extras = crate::database::repositories::recording_extras::RecordingExtrasRepository::load(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load notes and consent: {}", e))?;
    let mut notes: Vec<String> = extras.notes.iter().map(|n| n.text.clone()).collect();
    notes.extend(load_notes(pool, meeting_id).await?);

    let payload = OutcomePayload {
        session: SessionPart {
            id: meeting.id.clone(),
            title: meeting.title.clone(),
            started_at,
            duration,
            // Per-meeting spoken languages are not recorded yet; the transcript
            // path does not persist a language per line.
            languages: vec![],
            tag: meeting.tag.clone(),
        },
        outcome: OutcomePart {
            summary: outcome.summary,
            decisions: outcome.decisions,
            actions: outcome.actions,
            notes,
        },
        transcript,
        consent: if webhook.send_consent { extras.consent } else { None },
        device: device.clone(),
        sent_at: chrono::Utc::now().to_rfc3339(),
    };
    serde_json::to_value(payload).map_err(|e| format!("Failed to serialize outcome payload: {}", e))
}

/// Queues and starts one outcome delivery. `outcome.updated` when this
/// destination already received this meeting's outcome, else `outcome.created`.
pub async fn send_outcome(
    pool: &SqlitePool,
    meeting_id: &str,
    webhook: Webhook,
    device: &DeviceInfo,
) -> Result<WebhookDelivery, String> {
    let already = WebhookDeliveriesRepository::has_delivered_outcome(pool, meeting_id, &webhook.id)
        .await
        .map_err(|e| format!("Failed to check earlier sends: {}", e))?;
    let event_type = if already { OUTCOME_UPDATED } else { OUTCOME_CREATED };

    let payload = build_outcome_payload(pool, meeting_id, &webhook, device).await?;
    let body = serde_json::to_string(&payload)
        .map_err(|e| format!("Failed to serialize outcome payload: {}", e))?;

    let delivery = WebhookDeliveriesRepository::create_pending_for_meeting(
        pool,
        &webhook.id,
        event_type,
        &body,
        &webhook.payload_mode,
        Some(meeting_id),
    )
    .await
    .map_err(|e| format!("Failed to queue outcome delivery: {}", e))?;

    delivery_worker::spawn_attempt(pool.clone(), webhook, delivery.clone());
    Ok(delivery)
}

/// Waits (bounded) for a delivery's first attempt to be recorded, so callers
/// can tell "sent" from "retrying" without blocking indefinitely.
pub async fn wait_for_first_attempt(
    pool: &SqlitePool,
    delivery_id: &str,
    timeout: std::time::Duration,
) -> Option<WebhookDelivery> {
    let start = std::time::Instant::now();
    loop {
        match WebhookDeliveriesRepository::get(pool, delivery_id).await {
            Ok(Some(d)) if d.attempt_count > 0 => return Some(d),
            Ok(Some(_)) => {}
            _ => return None,
        }
        if start.elapsed() >= timeout {
            return None;
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
}

/// Notes from the desktop notes editor, one entry per non-empty line, list
/// markers removed (notes typed during a v2 recording come from
/// `meeting_typed_notes` instead).
async fn load_notes(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<String>, String> {
    let row: Option<(Option<String>,)> =
        sqlx::query_as("SELECT notes_markdown FROM meeting_notes WHERE meeting_id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("Failed to load notes: {}", e))?;
    Ok(row
        .and_then(|r| r.0)
        .map(|md| md.lines().filter_map(list_item_text).collect())
        .unwrap_or_default())
}

fn recording_duration(
    started_at: Option<&str>,
    ended_at: Option<&str>,
    line_ends: impl Iterator<Item = f64>,
) -> f64 {
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
    if let (Some(start), Some(end)) = (started_at.and_then(parse), ended_at.and_then(parse)) {
        let secs = (end - start).num_milliseconds() as f64 / 1000.0;
        if secs > 0.0 {
            return secs;
        }
    }
    line_ends.fold(0.0, f64::max)
}

/// "Speaker A", "Speaker B", … by first appearance, for unnamed voices.
#[derive(Default)]
struct SpeakerLetters(HashMap<Option<String>, String>);

impl SpeakerLetters {
    fn label(&mut self, id: Option<&str>) -> String {
        let n = self.0.len();
        self.0
            .entry(id.map(str::to_owned))
            .or_insert_with(|| {
                let suffix = if n < 26 {
                    ((b'A' + n as u8) as char).to_string()
                } else {
                    (n + 1).to_string()
                };
                format!("Speaker {}", suffix)
            })
            .clone()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Preamble,
    Summary,
    Decisions,
    Actions,
    Other,
}

/// Splits summary markdown into summary / decisions / actions by section
/// heading. Headings arrive as `## Title` or a bold line `**Title**`
/// (templates render the latter). Titles are matched loosely so every bundled
/// template maps: "Summary"/"Overview", "Key Decisions"/"Decisions",
/// "Action Items"/"Next Steps". Without a summary heading, the text before the
/// first heading is the summary.
pub fn parse_outcome_markdown(markdown: &str) -> OutcomeContent {
    let mut out = OutcomeContent::default();
    let mut section = Section::Preamble;
    let mut summary_lines: Vec<&str> = vec![];
    let mut preamble_lines: Vec<&str> = vec![];

    // The summary is translated into the meeting's language, headings included
    // ("Opsummering", "Beslutninger"), so the English words below can miss every
    // heading. Then the template's own order (Summary, Decisions, Actions) decides.
    let english_headings = markdown.lines().any(|l| {
        heading_title(l).is_some_and(|t| english_section(&t.to_lowercase()).is_some())
    });
    let mut positional = 0usize;

    for line in markdown.lines() {
        if let Some(title) = heading_title(line) {
            let t = title.to_lowercase();
            let is_doc_title = line.trim_start().starts_with("# ") && section == Section::Preamble;
            section = if let Some(known) = english_section(&t) {
                known
            } else if is_doc_title {
                Section::Preamble // the document title
            } else if !english_headings {
                positional += 1;
                match positional {
                    1 => Section::Summary,
                    2 => Section::Decisions,
                    3 => Section::Actions,
                    _ => Section::Other,
                }
            } else {
                Section::Other
            };
            continue;
        }
        match section {
            Section::Preamble => preamble_lines.push(line),
            Section::Summary => summary_lines.push(line),
            Section::Decisions => out.decisions.extend(list_item_text(line)),
            Section::Actions => out.actions.extend(list_item_text(line)),
            Section::Other => {}
        }
    }

    let chosen = if summary_lines.iter().any(|l| !l.trim().is_empty()) {
        summary_lines
    } else {
        preamble_lines
    };
    out.summary = chosen
        .iter()
        .map(|l| strip_inline(l.trim()))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string();
    out
}

fn english_section(lowercase_title: &str) -> Option<Section> {
    let t = lowercase_title;
    if t.contains("decision") {
        Some(Section::Decisions)
    } else if t.contains("action") || t.contains("next step") || t.contains("to-do") || t.contains("todo") {
        Some(Section::Actions)
    } else if t.contains("summary") || t.contains("overview") {
        Some(Section::Summary)
    } else {
        None
    }
}

/// Splits a leading or trailing timestamp off an outcome item: "[21:14] Launch
/// moves", "Launch moves (21:14)", "21:14 – Launch moves". Returns the moment
/// in seconds and the text without it. Summaries are written from `[mm:ss]`
/// stamped lines, so items often carry one; many don't, which is fine.
pub fn split_timestamp(item: &str) -> (Option<f64>, String) {
    fn parse(stamp: &str) -> Option<f64> {
        let parts: Vec<&str> = stamp.split(':').collect();
        if parts.len() < 2 || parts.len() > 3 || parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) {
            return None;
        }
        let nums: Vec<f64> = parts.iter().map(|p| p.parse::<f64>().unwrap_or(0.0)).collect();
        Some(nums.iter().fold(0.0, |acc, n| acc * 60.0 + n))
    }
    let text = item.trim();
    // Leading: "[21:14] …", "(21:14) …", "21:14 – …", "21:14: …"
    let (open, close) = match text.chars().next() {
        Some('[') => (Some('['), ']'),
        Some('(') => (Some('('), ')'),
        _ => (None, ' '),
    };
    if open.is_some() {
        if let Some(end) = text.find(close) {
            if let Some(t) = parse(&text[1..end]) {
                let rest = text[end + 1..].trim_start_matches(|c: char| c == ' ' || c == '-' || c == '–' || c == ':');
                return (Some(t), rest.trim().to_string());
            }
        }
    } else if let Some(end) = text.find(|c: char| c == ' ') {
        if let Some(t) = parse(text[..end].trim_end_matches(':')) {
            let rest = text[end..].trim_start_matches(|c: char| c == ' ' || c == '-' || c == '–' || c == ':');
            return (Some(t), rest.trim().to_string());
        }
    }
    // Trailing: "… (21:14)" / "… [21:14]"
    for (o, c) in [('(', ')'), ('[', ']')] {
        if text.ends_with(c) {
            if let Some(start) = text.rfind(o) {
                if let Some(t) = parse(&text[start + 1..text.len() - 1]) {
                    return (Some(t), text[..start].trim_end().to_string());
                }
            }
        }
    }
    (None, text.to_string())
}

/// Splits the owner off an action item the way the standard template writes it:
/// "Re-cut the QA plan — Owner: Mette, Due: Friday. Reference: \"...\" @ 21:14".
/// Returns the task (with a due date kept, the quoted reference dropped) and the
/// owner's name. An item with no "Owner:" comes back untouched with no owner, so
/// outcomes written before this (or by another template) read as they did.
pub fn split_owner(item: &str) -> (String, Option<String>) {
    let text = item.trim();
    let lower = text.to_lowercase();
    let Some(at) = lower.find("owner:") else {
        return (text.to_string(), None);
    };
    // ASCII-only marker, so the byte offset is the same in `text` unless lowercasing
    // changed lengths; fall back to untouched text then.
    if !text.is_char_boundary(at) || !text.is_char_boundary(at + 6) {
        return (text.to_string(), None);
    }
    let head = text[..at].trim_end_matches(|c: char| c.is_whitespace() || "—–-,;(".contains(c));
    let after = &text[at + 6..];
    let after_lower = after.to_lowercase();
    let mut end = after.len();
    for stop in [", due", "; due", " due:", ". reference", ", reference", " reference:", ")", "\n"] {
        if let Some(i) = after_lower.find(stop) {
            if after.is_char_boundary(i) {
                end = end.min(i);
            }
        }
    }
    let owner = after[..end].trim().trim_matches(|c: char| c == '*' || c == '.' || c == ',').trim().to_string();
    let owner = match owner.to_lowercase().as_str() {
        "" | "none" | "unassigned" | "tbd" | "n/a" | "unknown" => None,
        _ => Some(owner),
    };
    let mut task = head.to_string();
    if let Some(i) = after_lower.find("due:") {
        let due = after[i + 4..].split(|c| c == '.' || c == '@' || c == '\n').next().unwrap_or("").trim();
        let due_lower = due.to_lowercase();
        if !due.is_empty() && !["none", "n/a", "tbd", "unspecified"].contains(&due_lower.as_str()) {
            task = format!("{}, due {}", task, due.trim_end_matches(|c: char| c == ',' || c == '.'));
        }
    }
    if task.is_empty() {
        return (text.to_string(), None);
    }
    (task, owner)
}

fn heading_title(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix('#') {
        let rest = rest.trim_start_matches('#');
        if rest.starts_with(' ') {
            return Some(strip_inline(rest.trim()).trim_end_matches(':').to_string());
        }
    }
    let bold = trimmed.strip_prefix("**")?.strip_suffix("**").or_else(|| {
        trimmed.strip_prefix("**")?.strip_suffix("**:")
    })?;
    if bold.is_empty() || bold.contains("**") {
        return None;
    }
    Some(bold.trim().trim_end_matches(':').to_string())
}

/// Text of a list item ("- x", "* x", "1. x", "- [ ] x"), or of a plain
/// non-empty line; `None` for blank lines and table rules.
fn list_item_text(line: &str) -> Option<String> {
    let mut t = line.trim();
    if t.is_empty() || t.chars().all(|c| matches!(c, '-' | '|' | ':' | ' ')) {
        return None;
    }
    for marker in ["- ", "* ", "+ ", "• "] {
        if let Some(rest) = t.strip_prefix(marker) {
            t = rest;
            break;
        }
    }
    if let Some(dot) = t.find(". ") {
        if dot > 0 && dot <= 3 && t[..dot].chars().all(|c| c.is_ascii_digit()) {
            t = &t[dot + 2..];
        }
    }
    for checkbox in ["[ ] ", "[x] ", "[X] "] {
        if let Some(rest) = t.strip_prefix(checkbox) {
            t = rest;
        }
    }
    let text = strip_inline(t.trim());
    (!text.is_empty()).then_some(text)
}

fn strip_inline(s: &str) -> String {
    s.replace("**", "").replace("__", "")
}

#[cfg(target_os = "macos")]
pub(crate) fn device_model() -> String {
    sysctl_string("hw.model").unwrap_or_else(|| "Mac".to_string())
}

#[cfg(target_os = "ios")]
pub(crate) fn device_model() -> String {
    sysctl_string("hw.machine").unwrap_or_else(|| "iOS".to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub(crate) fn device_model() -> String {
    std::env::consts::OS.to_string()
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn sysctl_string(name: &str) -> Option<String> {
    use std::ffi::{c_char, c_int, c_void, CString};
    extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }
    let name = CString::new(name).ok()?;
    let mut len: usize = 0;
    // SAFETY: first call only queries the length; second writes at most `len` bytes into `buf`.
    unsafe {
        if sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) != 0 || len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        if sysctlbyname(name.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        buf.truncate(len);
        let s = String::from_utf8_lossy(&buf).trim_end_matches('\0').to_string();
        (!s.is_empty()).then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::tag::TagsRepository;
    use crate::database::repositories::transcript_edit::TranscriptEditsRepository;
    use crate::database::repositories::webhook::WebhooksRepository;
    use crate::test_support::{test_pool, TestReceiver};
    use chrono::Utc;
    use std::time::Duration;

    const MD: &str = "**Summary**\n\nScope for Q3 was cut to two things.\n\n**Key Decisions**\n\n- Launch date moves to 12 September.\n- **Danish** onboarding ships first.\n\n**Action Items**\n\n1. Re-cut the QA plan\n2. [ ] Ask Bergman for the price band\n\n**Discussion Highlights**\n\nLots of talk.";

    #[test]
    fn splits_an_owner_off_an_action() {
        let (task, owner) = split_owner("Re-cut the QA plan — Owner: Mette, Due: Friday. Reference: \"we need it\"");
        assert_eq!(task, "Re-cut the QA plan, due Friday");
        assert_eq!(owner.as_deref(), Some("Mette"));
        assert_eq!(split_owner("Write docs"), ("Write docs".into(), None));
        assert_eq!(split_owner("Ship it - Owner: Unassigned").1, None);
        assert_eq!(split_owner("Ship it (Owner: Jens)"), ("Ship it".into(), Some("Jens".into())));
    }

    #[test]
    fn translated_headings_map_by_template_order() {
        let o = parse_outcome_markdown(
            "# Dansk Sproglig Udfordring\n\n## Opsummering\nEn kort samtale.\n\n## Nøglebeslutninger\n- Vi starter nu\n\n## Handlingspunkter\n- [ ] **Skriv** — Owner: Mette\n\n## Diskussion\nMere.",
        );
        assert_eq!(o.summary, "En kort samtale.");
        assert_eq!(o.decisions, vec!["Vi starter nu"]);
        assert_eq!(o.actions.len(), 1);
    }

    #[test]
    fn parses_bold_section_headings() {
        let o = parse_outcome_markdown(MD);
        assert_eq!(o.summary, "Scope for Q3 was cut to two things.");
        assert_eq!(o.decisions, vec!["Launch date moves to 12 September.", "Danish onboarding ships first."]);
        assert_eq!(o.actions, vec!["Re-cut the QA plan", "Ask Bergman for the price band"]);
    }

    #[test]
    fn parses_hash_headings_and_falls_back_to_preamble_summary() {
        let o = parse_outcome_markdown("# Standup\nWe met.\n## Decisions\n* Ship it\n## Next steps\n- Write docs");
        assert_eq!(o.summary, "We met.");
        assert_eq!(o.decisions, vec!["Ship it"]);
        assert_eq!(o.actions, vec!["Write docs"]);
    }

    #[test]
    fn splits_timestamps_off_outcome_items() {
        assert_eq!(split_timestamp("[21:14] Launch moves."), (Some(1274.0), "Launch moves.".into()));
        assert_eq!(split_timestamp("(21:14) – Launch moves."), (Some(1274.0), "Launch moves.".into()));
        assert_eq!(split_timestamp("21:14 – Launch moves."), (Some(1274.0), "Launch moves.".into()));
        assert_eq!(split_timestamp("Launch moves (1:02:03)"), (Some(3723.0), "Launch moves".into()));
        assert_eq!(split_timestamp("Ship at 12 noon"), (None, "Ship at 12 noon".into()));
        assert_eq!(split_timestamp("Q3: scope"), (None, "Q3: scope".into()));
    }

    #[test]
    fn speaker_letters_follow_first_appearance() {
        let mut l = SpeakerLetters::default();
        assert_eq!(l.label(Some("x")), "Speaker A");
        assert_eq!(l.label(Some("y")), "Speaker B");
        assert_eq!(l.label(Some("x")), "Speaker A");
        assert_eq!(l.label(None), "Speaker C");
    }

    async fn seed_meeting(pool: &SqlitePool) {
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, started_at, ended_at) VALUES ('m1', 'Roadmap review', ?, ?, ?, ?)",
        )
        .bind(now)
        .bind(now)
        .bind("2026-07-28T14:02:00+00:00")
        .bind("2026-07-28T14:50:00+00:00")
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('s1', 'Mette', ?, ?)")
            .bind(now)
            .bind(now)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, speaker_id) VALUES
             ('l1', 'm1', 'Vi skærer.', '00:00', 1.0, 3.0, 's1'),
             ('l2', 'm1', 'Lock the scope.', '00:04', 4.0, 6.0, NULL)",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES ('m1', 'completed', ?, ?, ?)",
        )
        .bind(now)
        .bind(now)
        .bind(serde_json::json!({ "markdown": MD }).to_string())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO meeting_notes (meeting_id, notes_markdown, created_at, updated_at) VALUES ('m1', '- Bergman price — decide today\n\n- QA week is the real constraint', ?, ?)",
        )
        .bind(now)
        .bind(now)
        .execute(pool)
        .await
        .unwrap();
        TagsRepository::set_meeting_tag(pool, "m1", Some("Roadmap")).await.unwrap();
    }

    fn device() -> DeviceInfo {
        DeviceInfo { model: "Mac15,3".into(), app_version: "1.0.0".into() }
    }

    #[tokio::test]
    async fn payload_without_transcript_has_the_readme_shape() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        let hook = WebhooksRepository::create_destination(&pool, "Maskin", "https://x.test/h", None, false, true)
            .await
            .unwrap();

        let v = build_outcome_payload(&pool, "m1", &hook, &device()).await.unwrap();

        assert_eq!(v["session"]["id"], "m1");
        assert_eq!(v["session"]["title"], "Roadmap review");
        assert_eq!(v["session"]["startedAt"], "2026-07-28T14:02:00+00:00");
        assert_eq!(v["session"]["duration"], 2880.0);
        assert_eq!(v["session"]["tag"], "Roadmap");
        assert!(v["session"]["languages"].is_array());
        assert_eq!(v["outcome"]["summary"], "Scope for Q3 was cut to two things.");
        assert_eq!(v["outcome"]["decisions"].as_array().unwrap().len(), 2);
        assert_eq!(v["outcome"]["actions"].as_array().unwrap().len(), 2);
        assert_eq!(v["outcome"]["notes"], serde_json::json!(["Bergman price — decide today", "QA week is the real constraint"]));
        assert!(v.get("transcript").is_none());
        assert_eq!(v["device"]["model"], "Mac15,3");
        assert_eq!(v["device"]["appVersion"], "1.0.0");
        assert!(v["sentAt"].is_string());
    }

    #[tokio::test]
    async fn transcript_is_included_when_allowed_with_edits_applied() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        TranscriptEditsRepository::set(&pool, "m1", "l2", Some("Let's lock the scope."), None).await.unwrap();
        let hook = WebhooksRepository::create_destination(&pool, "CRM webhook", "https://x.test/h", None, true, true)
            .await
            .unwrap();

        let v = build_outcome_payload(&pool, "m1", &hook, &device()).await.unwrap();

        assert_eq!(
            v["transcript"],
            serde_json::json!([
                { "t": 1.0, "speaker": "Mette", "text": "Vi skærer.", "edited": false },
                { "t": 4.0, "speaker": "Speaker A", "text": "Let's lock the scope.", "edited": true },
            ])
        );
    }

    #[tokio::test]
    async fn first_send_is_created_and_a_resend_is_updated() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        let receiver = TestReceiver::start().await;
        let hook = WebhooksRepository::create_destination(&pool, "Maskin", &receiver.url, None, false, true)
            .await
            .unwrap();

        let first = send_outcome(&pool, "m1", hook.clone(), &device()).await.unwrap();
        assert_eq!(first.event_type, "outcome.created");
        assert_eq!(first.meeting_id.as_deref(), Some("m1"));
        assert_eq!(first.payload_hash.as_ref().map(String::len), Some(64));
        let done = wait_for_first_attempt(&pool, &first.id, Duration::from_secs(3)).await.unwrap();
        assert_eq!(done.status, "success");

        let second = send_outcome(&pool, "m1", hook, &device()).await.unwrap();
        assert_eq!(second.event_type, "outcome.updated");

        receiver.wait_for(2, Duration::from_secs(3)).await;
        let events: Vec<String> = receiver
            .captured()
            .iter()
            .map(|r| r.headers.get("x-skjald-event").unwrap().to_str().unwrap().to_string())
            .collect();
        assert_eq!(events, vec!["outcome.created", "outcome.updated"]);
    }

    #[tokio::test]
    async fn consent_and_typed_notes_follow_the_destination_flags() {
        use crate::database::repositories::recording_extras::*;
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        let consent = ConsentRecord {
            announced_at: "2026-07-28T14:02:07+00:00".into(),
            region: "DK".into(),
            language: "da".into(),
            wording: "Jeg optager det her møde. Optagelsen og referatet bliver på min telefon.".into(),
            strict: true,
            participants: vec![ConsentParticipant { name: "Mette".into(), agreed: true }],
        };
        RecordingExtrasRepository::save(
            &pool,
            "m1",
            &RecordingExtras {
                consent: Some(consent),
                notes: vec![TypedNote { t: 252.0, text: "Typed live".into() }],
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let with = WebhooksRepository::create_destination(&pool, "A", "https://x.test/a", None, false, true).await.unwrap();
        let without = WebhooksRepository::create_destination(&pool, "B", "https://x.test/b", None, false, false).await.unwrap();

        let v = build_outcome_payload(&pool, "m1", &with, &device()).await.unwrap();
        assert_eq!(v["consent"]["region"], "DK");
        assert_eq!(v["consent"]["announcedAt"], "2026-07-28T14:02:07+00:00");
        assert_eq!(v["consent"]["strict"], true);
        assert_eq!(v["consent"]["participants"][0]["name"], "Mette");
        assert_eq!(v["consent"]["participants"][0]["agreed"], true);
        assert_eq!(v["outcome"]["notes"][0], "Typed live");
        assert_eq!(v["outcome"]["notes"].as_array().unwrap().len(), 3);

        let v = build_outcome_payload(&pool, "m1", &without, &device()).await.unwrap();
        assert!(v.get("consent").is_none());
    }

    #[tokio::test]
    async fn no_outcome_means_nothing_to_send() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        sqlx::query("UPDATE summary_processes SET status = 'PENDING', result = NULL WHERE meeting_id = 'm1'")
            .execute(&pool)
            .await
            .unwrap();
        let hook = WebhooksRepository::create_destination(&pool, "Maskin", "https://x.test/h", None, false, true)
            .await
            .unwrap();
        assert!(build_outcome_payload(&pool, "m1", &hook, &device()).await.is_err());
    }

    #[tokio::test]
    async fn a_failed_rewrite_keeps_the_earlier_outcome() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        // The summary service keeps `result` when a rewrite fails or is running.
        for status in ["failed", "PENDING", "cancelled"] {
            sqlx::query("UPDATE summary_processes SET status = ? WHERE meeting_id = 'm1'")
                .bind(status)
                .execute(&pool)
                .await
                .unwrap();
            let outcome = load_outcome(&pool, "m1").await.unwrap();
            assert!(outcome.is_some_and(|o| !o.summary.is_empty()), "status {status}");
        }
    }
}
