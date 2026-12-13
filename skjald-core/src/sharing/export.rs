//! Export a session as a file (design prototype "Export"): PDF, Word, Markdown,
//! or an email recap. Built from the corrected transcript (edits applied,
//! marked), the outcome and the user's notes. With speaker names off, voices
//! become "Speaker A, B, C". The recording is only included when asked for.
//!
//! Word and PDF are written directly (a .docx is a zip of XML parts; the PDF
//! uses the standard Helvetica/Courier fonts every reader has), so export adds
//! no document-rendering dependency and works on every platform, iOS included.

use crate::database::repositories::recording_extras::RecordingExtrasRepository;
use super::outcome::{load_outcome, split_timestamp};
use super::read::{self, apply_edits};
use serde::Deserialize;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Include {
    pub outcome: bool,
    pub transcript: bool,
    pub speakers: bool,
    pub recording: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub t: Option<f64>,
    pub text: String,
    /// Ticked off on the session screen (actions only; `sessions::ticks`).
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub t: Option<f64>,
    pub speaker: Option<String>,
    pub text: String,
    pub edited: bool,
}

/// Everything an export can contain, already resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    pub title: String,
    /// "Tue 28 July 2026 · 14:02 · 48 min · Roadmap"
    pub meta: String,
    pub summary: String,
    pub decisions: Vec<Item>,
    pub actions: Vec<Item>,
    pub notes: Vec<Item>,
    pub lines: Vec<Line>,
    /// "Announced 28 July 2026 14:02 · DK · “…”"
    pub consent: Option<String>,
}

pub fn clock(t: f64) -> String {
    let s = t.max(0.0).floor() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn stamp(t: Option<f64>) -> String {
    t.filter(|t| *t >= 0.0).map(|t| format!("[{}] ", clock(t))).unwrap_or_default()
}

pub async fn load_doc(pool: &SqlitePool, meeting_id: &str, include: Include) -> Result<Doc, String> {
    let meeting = read::meeting_metadata(pool, meeting_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Session not found".to_string())?;
    let outcome = load_outcome(pool, meeting_id).await?.unwrap_or_default();
    let raw = read::all_transcripts(pool, meeting_id)
        .await
        .map_err(|e| e.to_string())?;
    let edits = read::edits_for_meeting(pool, meeting_id).await.map_err(|e| e.to_string())?;
    let resolved = apply_edits(&raw, &edits);
    let ids: Vec<String> = resolved.iter().filter_map(|l| l.speaker_id.clone()).collect();
    let names: HashMap<String, String> = read::speakers_by_ids(pool, &ids)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|s| (s.id, s.display_name))
        .collect();
    let extras = RecordingExtrasRepository::load(pool, meeting_id).await.map_err(|e| e.to_string())?;

    // Names, or "Speaker A, B, C" by first appearance when names stay home.
    let mut letters: HashMap<String, String> = HashMap::new();
    let mut speaker_label = |id: &Option<String>| -> Option<String> {
        let id = id.as_ref()?;
        if include.speakers {
            return names.get(id).cloned();
        }
        let n = letters.len();
        Some(
            letters
                .entry(id.clone())
                .or_insert_with(|| format!("Speaker {}", (b'A' + (n % 26) as u8) as char))
                .clone(),
        )
    };
    let lines = resolved
        .iter()
        .map(|l| Line { t: l.t, speaker: speaker_label(&l.speaker_id), text: l.text.clone(), edited: l.edited })
        .collect();

    let start = meeting
        .started_at
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&chrono::Local))
        .unwrap_or_else(|| meeting.created_at.0.with_timezone(&chrono::Local));
    let duration = match (meeting.started_at.as_deref(), meeting.ended_at.as_deref()) {
        (Some(a), Some(b)) => match (chrono::DateTime::parse_from_rfc3339(a), chrono::DateTime::parse_from_rfc3339(b)) {
            (Ok(a), Ok(b)) => Some((b - a).num_seconds() as f64),
            _ => None,
        },
        _ => None,
    }
    .or_else(|| raw.iter().filter_map(|l| l.audio_end_time).fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x)))));
    let mut meta = vec![start.format("%a %-d %B %Y · %H:%M").to_string()];
    if let Some(d) = duration.filter(|d| *d > 0.0) {
        meta.push(format!("{} min", ((d / 60.0).round() as i64).max(1)));
    }
    if let Some(tag) = meeting.tag.clone() {
        meta.push(tag);
    }
    // Professional use: the person or case and the Draft or Reviewed mark (nothing while it is off).
    meta.extend(crate::professional::export_lines(pool, meeting_id).await);

    let ticks = crate::sessions::ticks::load_ticks(pool, meeting_id).await.map_err(|e| e.to_string())?;
    let items = |list: Vec<String>, ticked: bool| {
        list.into_iter()
            .map(|i| {
                let done = ticked && ticks.contains(&crate::sessions::ticks::action_key(&i));
                let (t, text) = split_timestamp(&i);
                Item { t, text, done }
            })
            .collect::<Vec<_>>()
    };
    Ok(Doc {
        title: meeting.title,
        meta: meta.join(" · "),
        summary: outcome.summary,
        decisions: items(outcome.decisions, false),
        actions: items(outcome.actions, true),
        notes: extras.notes.iter().map(|n| Item { t: Some(n.t).filter(|t| *t >= 0.0), text: n.text.clone(), done: false }).collect(),
        lines,
        consent: extras.consent.as_ref().map(consent_text),
    })
}

/// "Announced 28 July 2026 14:02 · DK · “…”", then, where people were asked one
/// by one, who agreed ("Everyone agreed: Mette, Jonas").
fn consent_text(c: &crate::database::repositories::recording_extras::ConsentRecord) -> String {
    let when = chrono::DateTime::parse_from_rfc3339(&c.announced_at)
        .map(|d| d.with_timezone(&chrono::Local).format("%-d %B %Y %H:%M").to_string())
        .unwrap_or_else(|_| c.announced_at.clone());
    let mut text = format!("Announced {} · {} · “{}”", when, c.region, c.wording);
    if let Some(tally) = c.tally() {
        text += &format!(" · {}", tally);
    }
    text
}

// ---------------------------------------------------------------------------
// Markdown and email
// ---------------------------------------------------------------------------

pub fn markdown(doc: &Doc, include: Include) -> String {
    let mut out = format!("# {}\n\n_{}_\n", doc.title, doc.meta);
    if include.outcome {
        if !doc.summary.is_empty() {
            out += &format!("\n## Summary\n\n{}\n", doc.summary);
        }
        if !doc.decisions.is_empty() {
            out += "\n## Decisions\n\n";
            for (i, d) in doc.decisions.iter().enumerate() {
                out += &format!("{}. {}{}\n", i + 1, stamp(d.t), d.text);
            }
        }
        if !doc.actions.is_empty() {
            out += "\n## Actions\n\n";
            for a in &doc.actions {
                out += &format!("- [{}] {}{}\n", if a.done { 'x' } else { ' ' }, stamp(a.t), a.text);
            }
        }
        if !doc.notes.is_empty() {
            out += "\n## Your notes\n\n";
            for n in &doc.notes {
                out += &format!("- {}{}\n", stamp(n.t), n.text);
            }
        }
    }
    if include.transcript && !doc.lines.is_empty() {
        out += "\n## Transcript\n\n";
        for l in &doc.lines {
            let who = l.speaker.as_deref().map(|s| format!(" {}:", s)).unwrap_or_default();
            let edited = if l.edited { " _(edited)_" } else { "" };
            out += &format!("**{}{}** {}{}\n\n", stamp(l.t).trim_end(), who, l.text, edited);
        }
    }
    if let Some(c) = &doc.consent {
        out += &format!("\n## Consent\n\n{}\n", c);
    }
    out += "\n---\n\nWritten on this device by Skjald.\n";
    out
}

/// Plain text, actions on top, ready to send.
pub fn email_recap(doc: &Doc) -> String {
    let mut out = format!("{}\n{}\n", doc.title, doc.meta);
    if !doc.actions.is_empty() {
        out += "\nACTIONS\n";
        for a in &doc.actions {
            out += &format!("- [{}] {}\n", if a.done { 'x' } else { ' ' }, a.text);
        }
    }
    if !doc.decisions.is_empty() {
        out += "\nDECISIONS\n";
        for d in &doc.decisions {
            out += &format!("- {}\n", d.text);
        }
    }
    if !doc.summary.is_empty() {
        out += &format!("\nSUMMARY\n{}\n", doc.summary);
    }
    if !doc.notes.is_empty() {
        out += "\nNOTES\n";
        for n in &doc.notes {
            out += &format!("- {}\n", n.text);
        }
    }
    out
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out += &format!("%{:02X}", b),
        }
    }
    out
}

pub fn mailto(doc: &Doc) -> String {
    mailto_for(&doc.title, &email_recap(doc))
}

/// `mailto:?subject=...&body=...`, both percent-encoded.
pub fn mailto_for(subject: &str, body: &str) -> String {
    format!("mailto:?subject={}&body={}", url_encode(subject), url_encode(body))
}

// ---------------------------------------------------------------------------
// Word (.docx)
// ---------------------------------------------------------------------------

/// Escapes text for an XML part. Control characters other than tab, newline and carriage return
/// are not allowed in XML 1.0 at all (not even as references), and a Word file that holds one
/// fails to open, so they are dropped.
fn xml_escape(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(*c, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}'))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn para(style: Option<&str>, runs: &[(&str, bool, bool)]) -> String {
    let p_pr = style.map(|s| format!("<w:pPr><w:pStyle w:val=\"{}\"/></w:pPr>", s)).unwrap_or_default();
    let runs: String = runs
        .iter()
        .filter(|(t, _, _)| !t.is_empty())
        .map(|(text, bold, muted)| {
            let mut r_pr = String::new();
            if *bold {
                r_pr += "<w:b/>";
            }
            if *muted {
                r_pr += "<w:color w:val=\"6B655F\"/>";
            }
            let r_pr = if r_pr.is_empty() { String::new() } else { format!("<w:rPr>{}</w:rPr>", r_pr) };
            format!("<w:r>{}<w:t xml:space=\"preserve\">{}</w:t></w:r>", r_pr, xml_escape(text))
        })
        .collect();
    format!("<w:p>{}{}</w:p>", p_pr, runs)
}

/// The marker in front of a list item in Word and PDF: a number, "[x]" / "[ ]" for to-dos (as
/// in Markdown; the standard PDF fonts have no tick glyph), or a bullet.
fn list_prefix(index: usize, numbered: bool, ticks: bool, done: bool) -> String {
    if numbered {
        format!("{}. ", index + 1)
    } else if ticks {
        format!("[{}] ", if done { 'x' } else { ' ' })
    } else {
        "• ".to_string()
    }
}

pub fn docx(doc: &Doc, include: Include) -> Result<Vec<u8>, String> {
    let mut body = String::new();
    body += &para(Some("Title"), &[(&doc.title, false, false)]);
    body += &para(None, &[(&doc.meta, false, true)]);
    if include.outcome {
        if !doc.summary.is_empty() {
            body += &para(Some("Heading1"), &[("Summary", false, false)]);
            for p in doc.summary.split("\n\n") {
                body += &para(None, &[(p, false, false)]);
            }
        }
        for (heading, list, numbered, ticks) in [
            ("Decisions", &doc.decisions, true, false),
            ("Actions", &doc.actions, false, true),
            ("Your notes", &doc.notes, false, false),
        ] {
            if list.is_empty() {
                continue;
            }
            body += &para(Some("Heading1"), &[(heading, false, false)]);
            for (i, item) in list.iter().enumerate() {
                let prefix = list_prefix(i, numbered, ticks, item.done);
                // A ticked to-do is muted, as the session screen shows it struck through.
                body += &para(None, &[(&prefix, false, false), (&stamp(item.t), false, true), (&item.text, false, ticks && item.done)]);
            }
        }
    }
    if include.transcript && !doc.lines.is_empty() {
        body += &para(Some("Heading1"), &[("Transcript", false, false)]);
        for l in &doc.lines {
            let who = l.speaker.clone().map(|s| format!("{} ", s)).unwrap_or_default();
            body += &para(
                None,
                &[
                    (&stamp(l.t), false, true),
                    (&who, true, false),
                    (&l.text, false, false),
                    (if l.edited { " (edited)" } else { "" }, false, true),
                ],
            );
        }
    }
    if let Some(c) = &doc.consent {
        body += &para(Some("Heading1"), &[("Consent", false, false)]);
        body += &para(None, &[(c, false, false)]);
    }
    body += &para(None, &[("Written on this device by Skjald.", false, true)]);

    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\" w:header=\"0\" w:footer=\"0\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>",
        body
    );
    let styles = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Helvetica\" w:hAnsi=\"Helvetica\"/><w:sz w:val=\"22\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\"/></w:pPr></w:pPrDefault></w:docDefaults>\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/><w:rPr><w:b/><w:sz w:val=\"40\"/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"320\" w:after=\"120\"/><w:outlineLvl w:val=\"0\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"26\"/></w:rPr></w:style>\
</w:styles>";
    let parts: [(&str, String); 5] = [
        (
            "[Content_Types].xml",
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>".to_string(),
        ),
        (
            "_rels/.rels",
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>".to_string(),
        ),
        (
            "word/_rels/document.xml.rels",
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>".to_string(),
        ),
        ("word/document.xml", document),
        ("word/styles.xml", styles.to_string()),
    ];
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, content) in parts {
            zip.start_file(name, options).map_err(|e| e.to_string())?;
            zip.write_all(content.as_bytes()).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    Ok(buf.into_inner())
}

// ---------------------------------------------------------------------------
// PDF
// ---------------------------------------------------------------------------

/// Standard Helvetica widths (1/1000 em) for ASCII 32..=126, from the Adobe AFM.
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556,
    556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833,
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556,
    556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334,
    260, 334, 584,
];
const HELVETICA_BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556,
    556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833,
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611,
    556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389,
    280, 389, 584,
];

/// Maps a char to a WinAnsi byte (the standard fonts' encoding). Covers Danish,
/// German, Swedish, French and typographic punctuation; anything else is "?".
pub fn win_ansi(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        '\u{a0}'..='\u{ff}' => c as u32 as u8,
        '€' => 0x80,
        '‚' => 0x82,
        '„' => 0x84,
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '™' => 0x99,
        'Œ' => 0x8C,
        'œ' => 0x9C,
        'Š' => 0x8A,
        'š' => 0x9A,
        'Ž' => 0x8E,
        'ž' => 0x9E,
        // Other Latin letters (Polish, Czech, Turkish, Hungarian, Romanian...) drop their accent
        // rather than turning into "?"; scripts the standard fonts cannot draw stay "?".
        _ => fold_latin_extended_a(c).unwrap_or(b'?'),
    }
}

/// The base letter of a Latin Extended-A character (U+0100 to U+017F), one letter per code point.
/// The few that WinAnsi has itself (Œ œ Š š Ÿ Ž ž) are matched before this is asked.
fn fold_latin_extended_a(c: char) -> Option<u8> {
    const BASE: &[u8; 128] = b"AaAaAaCcCcCcCcDd\
DdEeEeEeEeEeGgGg\
GgGgHhHhIiIiIiIi\
IiIiJjKkkLlLlLlL\
lLlNnNnNnnNnOoOo\
OoOoRrRrRrSsSsSs\
SsTtTtTtUuUuUuUu\
UuUuWwYyYZzZzZzs";
    let cp = c as u32;
    (0x100..=0x17f).contains(&cp).then(|| BASE[(cp - 0x100) as usize])
}

#[derive(Clone, Copy, PartialEq)]
enum Font {
    Regular,
    Bold,
    Mono,
}

impl Font {
    fn name(self) -> &'static str {
        match self {
            Font::Regular => "F1",
            Font::Bold => "F2",
            Font::Mono => "F3",
        }
    }
    fn width(self, byte: u8, size: f32) -> f32 {
        let units = match self {
            Font::Mono => 600,
            Font::Regular | Font::Bold => {
                let table = if self == Font::Bold { &HELVETICA_BOLD } else { &HELVETICA };
                match byte {
                    32..=126 => table[(byte - 32) as usize],
                    0xC6 => 1000, // Æ
                    0xE6 => 889,  // æ
                    0xC0..=0xDE => 722,
                    _ => {
                        if self == Font::Bold {
                            611
                        } else {
                            556
                        }
                    }
                }
            }
        };
        units as f32 * size / 1000.0
    }
}

struct Pdf {
    pages: Vec<String>,
    current: String,
    y: f32,
}

const PAGE_W: f32 = 595.0;
const PAGE_H: f32 = 842.0;
const MARGIN: f32 = 56.0;

impl Pdf {
    fn new() -> Self {
        Self { pages: vec![], current: String::new(), y: PAGE_H - MARGIN }
    }

    fn ensure(&mut self, height: f32) {
        if self.y - height < MARGIN {
            self.pages.push(std::mem::take(&mut self.current));
            self.y = PAGE_H - MARGIN;
        }
    }

    fn gap(&mut self, h: f32) {
        self.y -= h;
    }

    /// Writes wrapped text: `prefix` (in its own font) then `text`, indented under the prefix.
    fn text(&mut self, prefix: &[(Font, f32, f32, String)], font: Font, size: f32, gray: f32, text: &str) {
        let leading = size * 1.4;
        let max = PAGE_W - 2.0 * MARGIN;
        let mut x0 = MARGIN;
        self.ensure(leading);
        for (pf, ps, pg, pt) in prefix {
            let bytes: Vec<u8> = pt.chars().map(win_ansi).collect();
            self.run(*pf, *ps, *pg, x0, &bytes);
            x0 += bytes.iter().map(|b| pf.width(*b, *ps)).sum::<f32>();
        }
        let indent = x0;
        let mut line: Vec<u8> = vec![];
        let mut width = 0.0;
        for word in text.split(' ') {
            let bytes: Vec<u8> = word.chars().map(win_ansi).collect();
            let w: f32 = bytes.iter().map(|b| font.width(*b, size)).sum();
            let space = if line.is_empty() { 0.0 } else { font.width(b' ', size) };
            if !line.is_empty() && indent + width + space + w > MARGIN + max {
                self.run(font, size, gray, indent, &line);
                self.y -= leading;
                self.ensure(leading);
                line.clear();
                width = 0.0;
            }
            if !line.is_empty() {
                line.push(b' ');
                width += space;
            }
            line.extend(bytes);
            width += w;
        }
        self.run(font, size, gray, indent, &line);
        self.y -= leading;
    }

    fn run(&mut self, font: Font, size: f32, gray: f32, x: f32, bytes: &[u8]) {
        let mut s = String::new();
        for b in bytes {
            match b {
                b'(' | b')' | b'\\' => {
                    s.push('\\');
                    s.push(*b as char);
                }
                32..=126 => s.push(*b as char),
                _ => s += &format!("\\{:03o}", b),
            }
        }
        self.current += &format!(
            "BT {} g /{} {:.1} Tf {:.2} {:.2} Td ({}) Tj ET\n",
            gray,
            font.name(),
            size,
            x,
            self.y - size,
            s
        );
    }

    fn finish(mut self) -> Vec<u8> {
        if !self.current.is_empty() || self.pages.is_empty() {
            self.pages.push(std::mem::take(&mut self.current));
        }
        let n = self.pages.len();
        // Objects: 1 catalog, 2 pages, 3-5 fonts, then page/content pairs.
        let mut objects: Vec<String> = vec![String::new(); 5 + 2 * n];
        objects[0] = "<< /Type /Catalog /Pages 2 0 R >>".into();
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 6 + 2 * i)).collect();
        objects[1] = format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), n);
        for (i, base) in ["Helvetica", "Helvetica-Bold", "Courier"].iter().enumerate() {
            objects[2 + i] =
                format!("<< /Type /Font /Subtype /Type1 /BaseFont /{} /Encoding /WinAnsiEncoding >>", base);
        }
        for (i, content) in self.pages.iter().enumerate() {
            let page = 6 + 2 * i;
            objects[page - 1] = format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> /Contents {} 0 R >>",
                PAGE_W, PAGE_H, page + 1
            );
            objects[page] = format!("<< /Length {} >>\nstream\n{}endstream", content.len(), content);
        }
        let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = vec![];
        for (i, obj) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{}\nendobj\n", i + 1, obj).as_bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for off in offsets {
            out.extend(format!("{:010} 00000 n \n", off).as_bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", objects.len() + 1, xref).as_bytes());
        out
    }
}

pub fn pdf(doc: &Doc, include: Include) -> Vec<u8> {
    let mut p = Pdf::new();
    let muted = 0.4;
    p.text(&[], Font::Bold, 20.0, 0.0, &doc.title);
    p.gap(2.0);
    p.text(&[], Font::Mono, 8.5, muted, &doc.meta.to_uppercase());
    let heading = |p: &mut Pdf, h: &str| {
        p.gap(14.0);
        p.ensure(40.0);
        p.text(&[], Font::Mono, 8.5, muted, &h.to_uppercase());
        p.gap(2.0);
    };
    if include.outcome {
        if !doc.summary.is_empty() {
            heading(&mut p, "Summary");
            for para in doc.summary.split("\n\n") {
                p.text(&[], Font::Regular, 11.5, 0.0, &para.replace('\n', " "));
                p.gap(4.0);
            }
        }
        for (h, list, numbered, ticks) in [
            ("Decisions", &doc.decisions, true, false),
            ("Actions", &doc.actions, false, true),
            ("Your notes", &doc.notes, false, false),
        ] {
            if list.is_empty() {
                continue;
            }
            heading(&mut p, h);
            for (i, item) in list.iter().enumerate() {
                let mut prefix = vec![(Font::Regular, 11.0, 0.0, list_prefix(i, numbered, ticks, item.done))];
                if item.t.is_some() {
                    prefix.push((Font::Mono, 9.0, muted, stamp(item.t)));
                }
                // A ticked to-do is gray, as the session screen mutes it.
                p.text(&prefix, Font::Regular, 11.0, if ticks && item.done { muted } else { 0.0 }, &item.text);
                p.gap(2.0);
            }
        }
    }
    if include.transcript && !doc.lines.is_empty() {
        heading(&mut p, "Transcript");
        for l in &doc.lines {
            let mut prefix = vec![(Font::Mono, 8.5, muted, stamp(l.t))];
            if let Some(s) = &l.speaker {
                prefix.push((Font::Bold, 10.5, 0.0, format!("{}  ", s)));
            }
            let text = if l.edited { format!("{} (edited)", l.text) } else { l.text.clone() };
            p.text(&prefix, Font::Regular, 10.5, 0.0, &text);
            p.gap(2.0);
        }
    }
    if let Some(c) = &doc.consent {
        heading(&mut p, "Consent");
        p.text(&[], Font::Regular, 10.0, 0.0, c);
    }
    p.gap(16.0);
    p.text(&[], Font::Mono, 8.0, muted, "WRITTEN ON THIS DEVICE BY SKJALD");
    p.finish()
}

// ---------------------------------------------------------------------------
// Files and the email draft
// ---------------------------------------------------------------------------

pub fn safe_file_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '-' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "Skjald session".to_string()
    } else {
        trimmed.chars().take(120).collect()
    }
}

/// Removes export folders older than `max_age`. Exports are copies of a
/// session (outcome, transcript); they must not outlive the session, its
/// deletion or the retention schedule. Each export gets its own folder, so
/// only whole, finished exports are removed.
pub fn clear_old_exports(exports_dir: &Path, max_age: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(exports_dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map(|age| age >= max_age)
            .unwrap_or(true);
        if path.is_dir() && old {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// Writes the export (`format`: "pdf", "docx" or "md") into its own folder under
/// `exports_dir`, plus the recording when `include.recording` is set, and returns the
/// files for the host to hand to the user (share sheet, Downloads).
pub async fn export_session(
    pool: &SqlitePool,
    exports_dir: &Path,
    meeting_id: &str,
    format: &str,
    include: Include,
) -> Result<Vec<String>, String> {
    let doc = load_doc(pool, meeting_id, include).await?;
    let (ext, bytes) = match format {
        "pdf" => ("pdf", pdf(&doc, include)),
        "docx" => ("docx", docx(&doc, include)?),
        "md" => ("md", markdown(&doc, include).into_bytes()),
        other => return Err(format!("Unknown export format: {}", other)),
    };
    // Earlier exports have been handed to the share sheet or copied to Downloads by now.
    clear_old_exports(exports_dir, std::time::Duration::from_secs(10 * 60));
    let dir = exports_dir.join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("{}.{}", safe_file_name(&doc.title), ext));
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    let mut files = vec![file.to_string_lossy().to_string()];
    if include.recording {
        let folder = read::meeting_metadata(pool, meeting_id)
            .await
            .map_err(|e| e.to_string())?
            .and_then(|m| m.folder_path);
        if let Some(audio) = folder.and_then(|f| crate::audio_files::find_audio_file(Path::new(&f)).ok()) {
            files.push(audio.to_string_lossy().to_string());
        }
    }
    Ok(files)
}

/// The recap's include flags: the outcome and the voices' names, no transcript, no recording.
pub const EMAIL_INCLUDE: Include = Include { outcome: true, transcript: false, speakers: true, recording: false };

/// The email recap as a `mailto:` link (opens a draft; nothing is sent).
pub async fn export_email(pool: &SqlitePool, meeting_id: &str) -> Result<String, String> {
    Ok(mailto(&load_doc(pool, meeting_id, EMAIL_INCLUDE).await?))
}

/// The email recap's subject and plain-text body, for a native mail composer.
pub async fn email_draft(pool: &SqlitePool, meeting_id: &str) -> Result<(String, String), String> {
    let doc = load_doc(pool, meeting_id, EMAIL_INCLUDE).await?;
    Ok((doc.title.clone(), email_recap(&doc)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Doc {
        Doc {
            title: "Roadmap review — Q3 scope".into(),
            meta: "Tue 28 July 2026 · 14:02 · 48 min · Roadmap".into(),
            summary: "Scope for Q3 was cut to two things.".into(),
            decisions: vec![Item { t: Some(1274.0), text: "Launch moves to 12 September.".into(), done: false }],
            actions: vec![
                Item { t: None, text: "Re-cut the QA plan".into(), done: false },
                Item { t: None, text: "Ask Bergman for the price band".into(), done: true },
            ],
            notes: vec![Item { t: Some(252.0), text: "Bergman price".into(), done: false }],
            lines: vec![Line { t: Some(1241.0), speaker: Some("Mette".into()), text: "Vi skærer (ned).".into(), edited: true }],
            consent: Some("Announced 28 July 2026 14:02 · DK · “Jeg optager …”".into()),
        }
    }
    #[test]
    fn the_consent_record_names_who_agreed() {
        use crate::database::repositories::recording_extras::{ConsentParticipant, ConsentRecord};
        let mut c = ConsentRecord {
            announced_at: "not a date".into(),
            region: "DE".into(),
            language: "de".into(),
            wording: "Ich zeichne auf.".into(),
            strict: true,
            participants: vec![
                ConsentParticipant { name: "Mette".into(), agreed: true },
                ConsentParticipant { name: "Jonas".into(), agreed: true },
            ],
        };
        let text = consent_text(&c);
        assert!(text.starts_with("Announced not a date · DE · “Ich zeichne auf.”"), "{text}");
        assert!(text.ends_with("· Everyone agreed: Mette, Jonas"), "{text}");
        c.participants.clear();
        assert!(!consent_text(&c).contains("agreed"), "no tally without participants");
    }

    const ALL: Include = Include { outcome: true, transcript: true, speakers: true, recording: false };

    #[test]
    fn markdown_has_every_section() {
        let md = markdown(&doc(), ALL);
        for needle in [
            "# Roadmap review — Q3 scope",
            "## Summary",
            "1. [21:14] Launch moves",
            "- [ ] Re-cut the QA plan",
            "- [x] Ask Bergman for the price band",
            "- [04:12] Bergman price",
            "**[20:41] Mette:** Vi skærer (ned). _(edited)_",
            "## Consent",
        ] {
            assert!(md.contains(needle), "missing {needle:?} in\n{md}");
        }
        assert!(!markdown(&doc(), Include { transcript: false, ..ALL }).contains("## Transcript"));
    }

    #[test]
    fn email_recap_puts_actions_first() {
        let text = email_recap(&doc());
        assert!(text.find("ACTIONS").unwrap() < text.find("DECISIONS").unwrap());
        assert!(text.contains("- [ ] Re-cut the QA plan\n"), "{text}");
        assert!(text.contains("- [x] Ask Bergman for the price band\n"), "{text}");
        assert!(mailto(&doc()).starts_with("mailto:?subject=Roadmap%20review%20%E2%80%94"));
    }

    #[test]
    fn docx_is_a_word_package() {
        let bytes = docx(&doc(), ALL).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        assert!(xml.contains("Roadmap review — Q3 scope"));
        assert!(xml.contains("Vi skærer (ned)."));
        assert!(zip.by_name("[Content_Types].xml").is_ok());
    }

    fn docx_xml(d: &Doc) -> String {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx(d, ALL).unwrap())).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
        xml
    }

    #[test]
    fn docx_marks_ticked_and_unticked_actions() {
        let xml = docx_xml(&doc());
        assert!(xml.contains("[ ] </w:t>"), "unticked marker missing");
        assert!(xml.contains("[x] </w:t>"), "ticked marker missing");
        assert_eq!(xml.matches("[x] </w:t>").count(), 1);
        // Decisions and notes keep their number and bullet.
        assert!(xml.contains("1. </w:t>"));
        assert!(xml.contains("• </w:t>"));
    }

    #[test]
    fn docx_drops_control_characters_xml_cannot_hold() {
        let mut d = doc();
        d.summary = "Before\u{0}\u{8}\u{b}\u{1b}After".into();
        d.lines[0].text = "tab\there \u{ffff}end".into();
        let xml = docx_xml(&d);
        assert!(xml.contains("BeforeAfter"));
        assert!(xml.contains("tab\there end"));
        assert!(!xml.chars().any(|c| matches!(c, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{ffff}')));
    }

    #[test]
    fn pdf_marks_ticked_and_unticked_actions() {
        let text = String::from_utf8_lossy(&pdf(&doc(), ALL)).to_string();
        assert!(text.contains("([ ] ) Tj"), "unticked marker missing");
        assert!(text.contains("([x] ) Tj"), "ticked marker missing");
        assert_eq!(text.matches("([x] ) Tj").count(), 1);
    }

    #[test]
    fn pdf_keeps_the_base_letter_of_latin_extended_names() {
        let mut d = doc();
        d.lines[0].speaker = Some("Łukasz Dąbrowski".into());
        let text = String::from_utf8_lossy(&pdf(&d, ALL)).to_string();
        assert!(text.contains("(Lukasz Dabrowski  ) Tj"), "name not folded");
    }

    #[test]
    fn pdf_is_well_formed_and_encodes_nordic_letters() {
        let bytes = pdf(&doc(), ALL);
        assert!(bytes.starts_with(b"%PDF-1.4"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/WinAnsiEncoding"));
        assert!(text.contains("startxref"));
        // "skærer": æ is WinAnsi 0xE6, written as an octal escape.
        assert!(text.contains("sk\\346rer"));
        assert!(text.contains("\\(ned\\)"));
    }

    #[test]
    fn long_transcripts_flow_onto_more_pages() {
        let mut d = doc();
        d.lines = (0..400).map(|i| Line { t: Some(i as f64), speaker: None, text: "word ".repeat(30), edited: false }).collect();
        let text = String::from_utf8_lossy(&pdf(&d, ALL)).to_string();
        let count: usize = text.split("/Count ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
        assert!(count > 5, "only {count} pages");
    }

    #[test]
    fn win_ansi_covers_the_eu_letters_we_ship() {
        for (c, b) in [('æ', 0xE6), ('ø', 0xF8), ('å', 0xE5), ('ß', 0xDF), ('é', 0xE9), ('—', 0x97), ('’', 0x92)] {
            assert_eq!(win_ansi(c), b, "{c}");
        }
        // Other Latin letters lose their accent; other scripts cannot be drawn.
        assert_eq!(win_ansi('ą'), b'a');
        assert_eq!(win_ansi('Ł'), b'L');
        assert_eq!(win_ansi('ő'), b'o');
        assert_eq!(win_ansi('ſ'), b's');
        assert_eq!(win_ansi('Ж'), b'?');
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(safe_file_name("A/B: c?"), "A-B- c-");
        assert_eq!(safe_file_name("  "), "Skjald session");
    }
}
