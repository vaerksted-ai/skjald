//! The written outcome (summary, decisions, actions) as the session screen and the send payload read
//! it: the stored summary markdown split into its parts.

use crate::database::repositories::summary::SummaryProcessesRepository;
use serde::Serialize;
use sqlx::SqlitePool;

/// The outcome as the summary model wrote it, split into its parts.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OutcomeContent {
    pub summary: String,
    /// The summary as topic groups with short bullets, when the model wrote it that way (`### Topic`
    /// then list items). Empty for a paragraph summary, which `summary` carries alone.
    pub sections: Vec<SummarySection>,
    pub decisions: Vec<String>,
    pub actions: Vec<String>,
}

/// One topic of a grouped summary: an optional heading and its bullets (each may end in a `[mm:ss]` stamp).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SummarySection {
    pub heading: Option<String>,
    pub bullets: Vec<String>,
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
    // Outcomes written before the cleaner dropped echoed prompt tags still carry them.
    let markdown = &crate::llm::text::clean_llm_markdown_detailed(markdown).markdown;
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

    // `### Topic` inside the summary groups its bullets; it does not end the summary section.
    let mut grouped: Vec<SummarySection> = vec![];

    for line in markdown.lines() {
        if section == Section::Summary && line.trim_start().starts_with("###") {
            if let Some(title) = heading_title(line) {
                grouped.push(SummarySection { heading: Some(title), bullets: vec![] });
                continue;
            }
        }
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
            Section::Summary => {
                summary_lines.push(line);
                if let Some(text) = list_item_text(line) {
                    if grouped.is_empty() {
                        grouped.push(SummarySection::default());
                    }
                    grouped.last_mut().unwrap().bullets.push(text);
                }
            }
            Section::Decisions => out.decisions.extend(list_item_text(line)),
            Section::Actions => out.actions.extend(list_item_text(line)),
            Section::Other => {}
        }
    }

    let summary_was_chosen = summary_lines.iter().any(|l| !l.trim().is_empty());
    let chosen = if summary_was_chosen { summary_lines } else { preamble_lines };
    // Grouped only when the model really wrote a list: a paragraph summary stays a paragraph.
    let wrote_list = chosen.iter().any(|l| {
        let t = l.trim_start();
        ["- ", "* ", "+ ", "\u{2022} "].iter().any(|m| t.starts_with(m))
    });
    if wrote_list && summary_was_chosen {
        out.sections = grouped.into_iter().filter(|g| !g.bullets.is_empty()).collect();
    }
    out.summary = chosen
        .iter()
        .filter(|l| !l.trim_start().starts_with("###"))
        .map(|l| strip_inline(l.trim()))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string();
    split_inline_labels(&mut out);
    out
}

/// A small model sometimes writes the whole outcome as one paragraph that ends "... To do: A; B." instead of
/// using headings. When there are no decision or action items, a trailing "To do:" / "Action items:" /
/// "Next steps:" label (and a "Decisions:" label) is split into its own list, and runs of spaces after a full
/// stop become paragraph breaks.
fn split_inline_labels(out: &mut OutcomeContent) {
    use once_cell::sync::Lazy;
    use regex::Regex;
    static ACTION_LABEL: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?is)(?:^|[\s.])(?:to[- ]?do|action items?|actions|next steps)\s*:\s*(.+)$").unwrap());
    static DECISION_LABEL: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?is)(?:^|[\s.])(?:key )?decisions?\s*:\s*(.+?)(?:\s+(?:to[- ]?do|action items?|actions|next steps)\s*:|$)").unwrap());
    static AFTER_STOP: Lazy<Regex> = Lazy::new(|| Regex::new(r"([.!?])[ \t]{2,}").unwrap());

    if out.decisions.is_empty() && out.actions.is_empty() {
        let items = |text: &str| -> Vec<String> {
            text.split([';', '\n'])
                .map(|i| i.trim().trim_start_matches(['-', '*', '\u{2022}']).trim().trim_end_matches('.').trim().to_string())
                .filter(|i| !i.is_empty())
                .collect()
        };
        let summary = out.summary.clone();
        let mut keep = summary.clone();
        if let Some(m) = ACTION_LABEL.captures(&summary) {
            out.actions = items(&m[1]);
            let whole = m.get(0).unwrap();
            keep.truncate(whole.start());
        }
        let head = keep.clone();
        if let Some(m) = DECISION_LABEL.captures(&head) {
            out.decisions = items(&m[1]);
            keep.truncate(m.get(0).unwrap().start());
        }
        if !out.actions.is_empty() || !out.decisions.is_empty() {
            out.summary = keep.trim().to_string();
        }
    }
    out.summary = AFTER_STOP.replace_all(&out.summary, "$1\n\n").trim().to_string();
}

fn english_section(lowercase_title: &str) -> Option<Section> {
    let t = lowercase_title;
    if t.contains("decision") {
        Some(Section::Decisions)
    } else if t.contains("action") || t.contains("next step") || t.contains("to-do") || t.contains("todo") || t.contains("to do") {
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
pub fn list_item_text(line: &str) -> Option<String> {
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
    // The model sometimes escapes the brackets ("\\[ ] x", "\\[ \\] x"), which would otherwise show up as text.
    for checkbox in [
        "[ ] ", "[x] ", "[X] ", "\\[ ] ", "\\[x] ", "\\[X] ", "\\[ \\] ", "\\[x\\] ", "\\[X\\] ",
    ] {
        if let Some(rest) = t.strip_prefix(checkbox) {
            t = rest;
            break;
        }
    }
    let text = strip_inline(t.trim());
    (!text.is_empty()).then_some(text)
}

fn strip_inline(s: &str) -> String {
    s.replace("**", "").replace("__", "")
}


#[cfg(test)]
mod tests {
    #[test]
    fn a_to_do_heading_is_the_actions_section() {
        let md = "## Summary\nWe met.\n## Key Decisions\n- Ship Friday\n## To do\n- [ ] Re-cut the plan \u{2014} Owner: Mette\n";
        let out = parse_outcome_markdown(md);
        assert_eq!(out.decisions.len(), 1);
        assert_eq!(out.actions.len(), 1, "the To do list is read as actions: {:?}", out.actions);
        assert!(out.actions[0].contains("Re-cut the plan"));
        assert_eq!(split_owner(&out.actions[0]).1.as_deref(), Some("Mette"));
    }

    use super::*;

    const MD: &str = "**Summary**\n\nScope for Q3 was cut to two things.\n\n**Key Decisions**\n\n- Launch date moves to 12 September.\n- **Danish** onboarding ships first.\n\n**Action Items**\n\n1. Re-cut the QA plan\n2. [ ] Ask Bergman for the price band\n\n**Discussion Highlights**\n\nLots of talk.";

    #[test]
    fn escaped_checkbox_is_not_kept_in_item_text() {
        assert_eq!(list_item_text("- \\[ ] Prepare recording setup.").as_deref(), Some("Prepare recording setup."));
        assert_eq!(list_item_text("- \\[ \\] Acquire bacon.").as_deref(), Some("Acquire bacon."));
        assert_eq!(list_item_text("- [x] Done thing").as_deref(), Some("Done thing"));
    }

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
    fn a_grouped_summary_keeps_its_topics_and_stamps() {
        let o = parse_outcome_markdown(
            "## Summary\n### Direction\n- Build a venture studio around AI agents. [02:10]\n- Buy small firms rather than start new ones. [05:41]\n### Targets\n- Accounting and legal first.\n\n## Key Decisions\n- Acquire, not build\n## Action Items\n- [ ] **List targets** \u{2014} Owner: Sebastian\n",
        );
        assert_eq!(o.sections.len(), 2);
        assert_eq!(o.sections[0].heading.as_deref(), Some("Direction"));
        assert_eq!(o.sections[0].bullets.len(), 2);
        assert_eq!(split_timestamp(&o.sections[0].bullets[1]).0, Some(341.0));
        assert_eq!(o.sections[1].bullets, vec!["Accounting and legal first."]);
        assert_eq!(o.decisions, vec!["Acquire, not build"]);
        assert_eq!(o.actions.len(), 1, "a topic heading does not end the summary or swallow the lists");
        assert!(!o.summary.contains("###"));
    }

    #[test]
    fn a_paragraph_summary_has_no_sections() {
        assert!(parse_outcome_markdown(MD).sections.is_empty());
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
}

#[cfg(test)]
mod inline_label_tests {
    use super::*;

    #[test]
    fn a_one_paragraph_outcome_gets_its_to_do_list() {
        let o = parse_outcome_markdown(
            "The meeting focused on progress.  Decisions were made to prioritize feedback. To do: Conduct user testing; Review bug reports.",
        );
        assert_eq!(o.actions, vec!["Conduct user testing".to_string(), "Review bug reports".to_string()]);
        assert!(o.summary.starts_with("The meeting focused on progress.\n\nDecisions were made"));
        assert!(!o.summary.contains("To do"));
    }

    #[test]
    fn an_old_outcome_with_an_echoed_tag_is_shown_without_it() {
        let o = parse_outcome_markdown("We met. To do: Call Anna.\n</document>");
        assert_eq!(o.actions, vec!["Call Anna".to_string()]);
        assert!(!o.summary.contains("document"));
    }

    #[test]
    fn headings_are_left_alone() {
        let o = parse_outcome_markdown("## Summary\nWe met.  Next steps: none yet.\n\n## Action items\n- Ship it\n");
        assert_eq!(o.actions, vec!["Ship it".to_string()]);
        assert!(o.summary.contains("Next steps: none yet."));
    }
}
