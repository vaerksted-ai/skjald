//! Checks a written outcome against the transcript it was written from.
//!
//! A model asked for "[mm:ss]" next to each point can write a time that no line of the meeting has.
//! The person then taps it, lands somewhere unrelated and trusts the point anyway. A time that cannot be
//! found among the transcript's own stamps is taken out, so the point stays and says nothing false about where
//! it was said.

use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

/// How far a written time may be from a transcript stamp and still count as that stamp. Whole seconds are
/// shown, so a model that rounds the other way is off by one.
const SLACK_SECONDS: u64 = 1;

fn stamp_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\[(\d{1,3}):(\d{2})\]").expect("valid stamp pattern"))
}

fn seconds(minutes: &str, secs: &str) -> Option<u64> {
    Some(minutes.parse::<u64>().ok()? * 60 + secs.parse::<u64>().ok()?)
}

/// Every "[mm:ss]" the transcript carries, in seconds.
fn stamps_in(transcript: &str) -> HashSet<u64> {
    stamp_pattern()
        .captures_iter(transcript)
        .filter_map(|c| seconds(&c[1], &c[2]))
        .collect()
}

/// Takes out each "[mm:ss]" in `markdown` that no line of `transcript` has (a second either way is
/// allowed). Returns the text and how many it took out. A leading space goes with the stamp, so
/// "He agreed. [05:12]" becomes "He agreed.".
pub fn remove_unknown_timestamps(markdown: &str, transcript: &str) -> (String, usize) {
    let known = stamps_in(transcript);
    let mut removed = 0usize;
    let mut out = String::with_capacity(markdown.len());
    let mut last = 0usize;
    for m in stamp_pattern().captures_iter(markdown) {
        let whole = m.get(0).expect("whole match");
        let found = seconds(&m[1], &m[2]).is_some_and(|s| {
            (s.saturating_sub(SLACK_SECONDS)..=s + SLACK_SECONDS).any(|near| known.contains(&near))
        });
        if found {
            continue;
        }
        let mut start = whole.start();
        if markdown[..start].ends_with(' ') {
            start -= 1;
        }
        // A stamp right after a previous removal can overlap its space; never go back past `last`.
        let start = start.max(last);
        out.push_str(&markdown[last..start]);
        last = whole.end();
        removed += 1;
    }
    out.push_str(&markdown[last..]);
    (out, removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRANSCRIPT: &str = "[00:03] Mette: We ship on Friday.\n[01:15] I will write the release notes.\n\nNotes typed during the meeting:\n[02:00] budget";

    #[test]
    fn a_time_the_transcript_has_stays() {
        let md = "- We ship on Friday. [00:03]\n- Release notes are written. [01:15]\n- Budget. [02:00]";
        assert_eq!(remove_unknown_timestamps(md, TRANSCRIPT), (md.to_string(), 0));
    }

    #[test]
    fn a_time_one_second_off_stays() {
        let md = "- Release notes. [01:16]";
        assert_eq!(remove_unknown_timestamps(md, TRANSCRIPT), (md.to_string(), 0));
    }

    #[test]
    fn a_time_no_line_has_is_taken_out_and_the_point_stays() {
        let md = "- We ship on Friday. [00:03]\n- The budget was cut by half. [07:42]\n- Action [00:59] later";
        let (out, removed) = remove_unknown_timestamps(md, TRANSCRIPT);
        assert_eq!(removed, 2);
        assert_eq!(out, "- We ship on Friday. [00:03]\n- The budget was cut by half.\n- Action later");
    }

    #[test]
    fn two_unknown_times_next_to_each_other_both_go() {
        let (out, removed) = remove_unknown_timestamps("Point [08:00] [09:00] end", TRANSCRIPT);
        assert_eq!(removed, 2);
        assert_eq!(out, "Point end");
    }

    #[test]
    fn a_transcript_with_no_times_leaves_no_time_standing() {
        let (out, removed) = remove_unknown_timestamps("- Point [00:03]", "just text");
        assert_eq!((out.as_str(), removed), ("- Point", 1));
    }

    #[test]
    fn other_brackets_are_not_times() {
        let md = "- Owner [Mette] and [x] and [1:2]";
        assert_eq!(remove_unknown_timestamps(md, TRANSCRIPT), (md.to_string(), 0));
    }
}
