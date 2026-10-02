//! Parsing of text transcripts (SRT, WebVTT, plain text) for import.
//!
//! Sources: Zoom / Teams / Meet exports (VTT, SRT), Otter and similar (TXT, SRT) and
//! pasted text. Cue formats keep their own timings; plain text without timestamps gets
//! estimated ones (about 2.5 words a second) so lines still order and scroll sensibly.

use anyhow::{anyhow, Result};
use regex::Regex;
use std::sync::OnceLock;

/// Extensions accepted as text transcripts (lowercase, no dot).
pub const TRANSCRIPT_EXTENSIONS: &[&str] = &["srt", "vtt", "txt"];

const WORDS_PER_SECOND: f64 = 2.5;
const MIN_LINE_SECONDS: f64 = 1.0;

pub fn is_transcript_extension(ext: &str) -> bool {
    TRANSCRIPT_EXTENSIONS.contains(&ext.to_lowercase().as_str())
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedLine {
    pub text: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub speaker: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ParsedTranscript {
    pub lines: Vec<ParsedLine>,
    /// True when the file carried its own timestamps; false when they were estimated.
    pub timed: bool,
}

impl ParsedTranscript {
    pub fn duration_seconds(&self) -> f64 {
        self.lines.iter().map(|l| l.end_seconds).fold(0.0, f64::max)
    }
}

/// Decode file bytes: UTF-8 (BOM stripped), UTF-16 with BOM, else lossy UTF-8.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, false);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

pub fn parse_transcript(bytes: &[u8]) -> Result<ParsedTranscript> {
    let text = decode_text(bytes).replace("\r\n", "\n").replace('\r', "\n");
    let parsed = if text.lines().any(|l| cue_timing(l).is_some()) {
        parse_cues(&text)
    } else {
        parse_plain(&text)
    };
    if parsed.lines.is_empty() {
        return Err(anyhow!("The transcript file has no text in it"));
    }
    Ok(parsed)
}

// ---------------------------------------------------------------------------
// Cue formats (SRT, WebVTT)
// ---------------------------------------------------------------------------

fn timing_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*((?:\d+:)?\d{1,2}:\d{2}(?:[.,]\d{1,3})?)\s*-->\s*((?:\d+:)?\d{1,2}:\d{2}(?:[.,]\d{1,3})?)")
            .unwrap()
    })
}

/// `[h:]mm:ss[.mmm]` (comma or dot) -> seconds.
fn clock_seconds(s: &str) -> Option<f64> {
    let s = s.replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [m, s] => (0.0, m.parse::<f64>().ok()?, s.parse::<f64>().ok()?),
        [h, m, s] => (h.parse::<f64>().ok()?, m.parse::<f64>().ok()?, s.parse::<f64>().ok()?),
        _ => return None,
    };
    Some(h * 3600.0 + m * 60.0 + sec)
}

fn cue_timing(line: &str) -> Option<(f64, f64)> {
    let caps = timing_re().captures(line)?;
    Some((clock_seconds(&caps[1])?, clock_seconds(&caps[2])?))
}

fn parse_cues(text: &str) -> ParsedTranscript {
    let mut raw: Vec<(f64, f64, Option<String>, String)> = Vec::new();

    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(ti) = lines.iter().position(|l| cue_timing(l).is_some()) else {
            continue; // WEBVTT header, NOTE, STYLE, REGION
        };
        let (start, end) = cue_timing(lines[ti]).unwrap();
        let mut voice: Option<String> = None;
        let mut parts: Vec<String> = Vec::new();
        for line in &lines[ti + 1..] {
            let (v, clean) = strip_markup(line);
            if voice.is_none() {
                voice = v;
            }
            if !clean.is_empty() {
                parts.push(clean);
            }
        }
        let body = parts.join(" ");
        if body.is_empty() {
            continue;
        }
        // Rolling auto-captions repeat the previous cue.
        if raw.last().map_or(false, |(_, _, _, prev)| *prev == body) {
            continue;
        }
        raw.push((start, end.max(start), voice, body));
    }

    let prefixed = apply_speaker_prefixes(raw.iter().map(|r| r.3.as_str()).collect());
    let lines = raw
        .into_iter()
        .zip(prefixed)
        .map(|((start, end, voice, body), prefix)| {
            let (speaker, text) = match (voice, prefix) {
                (Some(v), _) => (Some(v), body),
                (None, Some((name, rest))) => (Some(name), rest),
                (None, None) => (None, body),
            };
            ParsedLine { text, start_seconds: start, end_seconds: end, speaker }
        })
        .collect();
    ParsedTranscript { lines, timed: true }
}

/// Remove tags (`<c>`, `<00:01.000>`, `{\an8}`), decode the common entities and
/// return a `<v Name>` voice if the line has one.
fn strip_markup(line: &str) -> (Option<String>, String) {
    static VOICE: OnceLock<Regex> = OnceLock::new();
    static TAGS: OnceLock<Regex> = OnceLock::new();
    static ASS: OnceLock<Regex> = OnceLock::new();
    let voice_re = VOICE.get_or_init(|| Regex::new(r"<v(?:\.[^\s>]+)?\s+([^>]+)>").unwrap());
    let tags_re = TAGS.get_or_init(|| Regex::new(r"</?[^>]*>").unwrap());
    let ass_re = ASS.get_or_init(|| Regex::new(r"\{\\[^}]*\}").unwrap());

    let voice = voice_re.captures(line).map(|c| c[1].trim().to_string()).filter(|v| !v.is_empty());
    let clean = tags_re.replace_all(line, "");
    let clean = ass_re.replace_all(&clean, "");
    let clean = clean
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    (voice, clean.split_whitespace().collect::<Vec<_>>().join(" "))
}

// ---------------------------------------------------------------------------
// Speaker prefixes ("Anna Berg: hello")
// ---------------------------------------------------------------------------

/// `Name: rest` when `Name` looks like a person or "Speaker 2" and not like a sentence.
fn split_speaker_prefix(text: &str) -> Option<(String, String)> {
    let idx = text.find(':')?;
    let name = text[..idx].trim();
    let rest = text[idx + 1..].trim();
    if rest.is_empty() || name.is_empty() || name.chars().count() > 40 {
        return None;
    }
    if text[idx + 1..].chars().next().map_or(false, |c| !c.is_whitespace()) {
        return None; // "10:30", "https://"
    }
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.is_empty() || words.len() > 4 {
        return None;
    }
    let first = name.chars().next()?;
    if !(first.is_uppercase() || first.is_ascii_digit()) {
        return None;
    }
    if name.chars().any(|c| !(c.is_alphanumeric() || " .'-_()".contains(c))) {
        return None;
    }
    Some((name.to_string(), rest.to_string()))
}

/// Speaker prefixes are only trusted when most lines carry one; otherwise
/// "Note: ..." in ordinary prose would become a speaker.
fn apply_speaker_prefixes(texts: Vec<&str>) -> Vec<Option<(String, String)>> {
    let splits: Vec<_> = texts.iter().map(|t| split_speaker_prefix(t)).collect();
    let with = splits.iter().filter(|s| s.is_some()).count();
    if texts.len() >= 2 && with * 10 >= texts.len() * 6 {
        splits
    } else {
        vec![None; texts.len()]
    }
}

// ---------------------------------------------------------------------------
// Plain text
// ---------------------------------------------------------------------------

/// Leading `[00:12]`, `(1:02:03)` or `0:12` at the start of a line.
fn leading_stamp_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[\[(]?((?:\d{1,2}:)?\d{1,2}:\d{2})[\])]?\s*[-–:]?\s*(.*)$").unwrap())
}

/// Otter style header: `Speaker 1  0:03` (name, then a timestamp, nothing else).
fn header_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(.{1,40}?)\s{2,}((?:\d{1,2}:)?\d{1,2}:\d{2})\s*$").unwrap())
}

fn estimate_seconds(text: &str) -> f64 {
    (text.split_whitespace().count() as f64 / WORDS_PER_SECOND).max(MIN_LINE_SECONDS)
}

fn parse_plain(text: &str) -> ParsedTranscript {
    struct Entry {
        start: Option<f64>,
        speaker: Option<String>,
        text: String,
    }
    let mut entries: Vec<Entry> = Vec::new();

    let all: Vec<&str> = text.lines().map(str::trim).collect();
    let blank_separated = all.iter().any(|l| l.is_empty());
    let mut pending_header: Option<(Option<String>, f64)> = None;
    let mut paragraph: Vec<String> = Vec::new();

    let flush = |entries: &mut Vec<Entry>, paragraph: &mut Vec<String>, header: &mut Option<(Option<String>, f64)>| {
        if paragraph.is_empty() {
            return;
        }
        let body = paragraph.join(" ");
        paragraph.clear();
        let (speaker, start) = match header.take() {
            Some((s, t)) => (s, Some(t)),
            None => (None, None),
        };
        entries.push(Entry { start, speaker, text: body });
    };

    for line in all {
        if line.is_empty() {
            flush(&mut entries, &mut paragraph, &mut pending_header);
            continue;
        }
        if let Some(c) = header_re().captures(line) {
            if let Some(t) = clock_seconds(&c[2]) {
                flush(&mut entries, &mut paragraph, &mut pending_header);
                pending_header = Some((Some(c[1].trim().to_string()), t));
                continue;
            }
        }
        if let Some(c) = leading_stamp_re().captures(line) {
            if let Some(t) = clock_seconds(&c[1]) {
                flush(&mut entries, &mut paragraph, &mut pending_header);
                let rest = c[2].trim().to_string();
                if rest.is_empty() {
                    pending_header = Some((None, t));
                } else {
                    entries.push(Entry { start: Some(t), speaker: None, text: rest });
                }
                continue;
            }
        }
        paragraph.push(line.to_string());
        if !blank_separated {
            flush(&mut entries, &mut paragraph, &mut pending_header);
        }
    }
    flush(&mut entries, &mut paragraph, &mut pending_header);

    // Speaker prefixes on entries that have no header speaker.
    let prefixed = apply_speaker_prefixes(entries.iter().map(|e| e.text.as_str()).collect());
    for (e, p) in entries.iter_mut().zip(prefixed) {
        if e.speaker.is_none() {
            if let Some((name, rest)) = p {
                e.speaker = Some(name);
                e.text = rest;
            }
        }
    }

    let timed = entries.iter().filter(|e| e.start.is_some()).count() * 2 > entries.len();
    let mut lines = Vec::with_capacity(entries.len());
    let mut cursor = 0.0f64;
    for i in 0..entries.len() {
        let start = match entries[i].start {
            Some(t) if timed => t,
            _ => cursor,
        };
        let natural_end = start + estimate_seconds(&entries[i].text);
        let end = match entries.get(i + 1).and_then(|n| n.start).filter(|_| timed) {
            Some(next) if next > start => next.min(natural_end.max(start + MIN_LINE_SECONDS)),
            _ => natural_end,
        };
        cursor = end;
        lines.push(ParsedLine {
            text: std::mem::take(&mut entries[i].text),
            start_seconds: start,
            end_seconds: end,
            speaker: entries[i].speaker.take(),
        });
    }
    ParsedTranscript { lines, timed }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_keeps_timings_and_joins_lines() {
        let srt = "1\n00:00:01,000 --> 00:00:03,500\nHello there,\nhow are you?\n\n2\n00:00:04,000 --> 00:00:06,000\n<i>Fine.</i>\n";
        let t = parse_transcript(srt.as_bytes()).unwrap();
        assert!(t.timed);
        assert_eq!(t.lines.len(), 2);
        assert_eq!(t.lines[0].text, "Hello there, how are you?");
        assert_eq!(t.lines[0].start_seconds, 1.0);
        assert_eq!(t.lines[0].end_seconds, 3.5);
        assert_eq!(t.lines[1].text, "Fine.");
        assert_eq!(t.duration_seconds(), 6.0);
    }

    #[test]
    fn vtt_voice_tags_and_header() {
        let vtt = "\u{feff}WEBVTT\n\nNOTE made by a tool\n\n1\n00:00:01.000 --> 00:00:02.000\n<v Anna Berg>Good morning &amp; welcome.</v>\n\n00:02.000 --> 00:03.000\n<v Jonas>Thanks.\n";
        let t = parse_transcript(vtt.as_bytes()).unwrap();
        assert_eq!(t.lines.len(), 2);
        assert_eq!(t.lines[0].speaker.as_deref(), Some("Anna Berg"));
        assert_eq!(t.lines[0].text, "Good morning & welcome.");
        assert_eq!(t.lines[1].speaker.as_deref(), Some("Jonas"));
        assert_eq!(t.lines[1].start_seconds, 2.0);
    }

    #[test]
    fn zoom_style_prefixes_become_speakers() {
        let vtt = "WEBVTT\n\n1\n00:00:01.000 --> 00:00:02.000\nAnna Berg: Hello\n\n2\n00:00:02.000 --> 00:00:03.000\nJonas: Hi Anna\n";
        let t = parse_transcript(vtt.as_bytes()).unwrap();
        assert_eq!(t.lines[0].speaker.as_deref(), Some("Anna Berg"));
        assert_eq!(t.lines[0].text, "Hello");
        assert_eq!(t.lines[1].speaker.as_deref(), Some("Jonas"));
    }

    #[test]
    fn a_stray_colon_is_not_a_speaker() {
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nNote: this is prose.\n\n2\n00:00:02,000 --> 00:00:03,000\nThe meeting starts at 10:30 sharp.\n\n3\n00:00:03,000 --> 00:00:04,000\nAnd that is all.\n";
        let t = parse_transcript(srt.as_bytes()).unwrap();
        assert!(t.lines.iter().all(|l| l.speaker.is_none()));
        assert_eq!(t.lines[0].text, "Note: this is prose.");
    }

    #[test]
    fn rolling_duplicate_cues_are_dropped() {
        let vtt = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nhello\n\n00:00:02.000 --> 00:00:03.000\nhello\n\n00:00:03.000 --> 00:00:04.000\nworld\n";
        assert_eq!(parse_transcript(vtt.as_bytes()).unwrap().lines.len(), 2);
    }

    #[test]
    fn plain_text_without_stamps_is_estimated() {
        let t = parse_transcript(b"First paragraph of talk.\n\nSecond paragraph of talk here.\n").unwrap();
        assert!(!t.timed);
        assert_eq!(t.lines.len(), 2);
        assert_eq!(t.lines[0].start_seconds, 0.0);
        assert!(t.lines[1].start_seconds >= t.lines[0].end_seconds);
    }

    #[test]
    fn plain_text_one_line_per_entry_without_blank_lines() {
        let t = parse_transcript(b"Anna: Hello\nJonas: Hi\nAnna: Shall we start?\n").unwrap();
        assert_eq!(t.lines.len(), 3);
        assert_eq!(t.lines[2].speaker.as_deref(), Some("Anna"));
        assert_eq!(t.lines[2].text, "Shall we start?");
    }

    #[test]
    fn inline_timestamps_are_kept() {
        let t = parse_transcript(b"[00:05] Welcome everyone.\n[00:12] Let's begin.\n[01:02:03] Closing words.\n").unwrap();
        assert!(t.timed);
        assert_eq!(t.lines[0].start_seconds, 5.0);
        assert_eq!(t.lines[1].start_seconds, 12.0);
        assert_eq!(t.lines[2].start_seconds, 3723.0);
    }

    #[test]
    fn otter_headers() {
        let t = parse_transcript(b"Anna Berg  0:03\nHello and welcome.\n\nJonas  0:10\nThanks for having me.\n").unwrap();
        assert!(t.timed);
        assert_eq!(t.lines[0].speaker.as_deref(), Some("Anna Berg"));
        assert_eq!(t.lines[0].start_seconds, 3.0);
        assert_eq!(t.lines[1].speaker.as_deref(), Some("Jonas"));
        assert_eq!(t.lines[1].text, "Thanks for having me.");
    }

    #[test]
    fn utf16_with_bom_is_decoded() {
        let mut bytes = vec![0xFF, 0xFE];
        for u in "Hei på deg".encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(parse_transcript(&bytes).unwrap().lines[0].text, "Hei på deg");
    }

    #[test]
    fn empty_file_is_an_error() {
        assert!(parse_transcript(b"  \n\n").is_err());
    }
}
