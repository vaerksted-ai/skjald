//! Finding a person's name in text, and taking it out.
//!
//! Pure functions, no I/O. Matching is case-insensitive with Unicode case
//! folding (so `Søren`, `SØREN`, `søren`, `Åse` and `åse` all match), respects
//! word boundaries (`Bergman` is not found in `Bergmann`, but is found in
//! `Bergman's` and `Anna-Bergman`), and lets any run of whitespace in the text
//! match the single space of a multi-word name.

use serde_json::Value;

/// What replaces a name in text.
pub const MARKER: &str = "[removed]";

/// A name to look for, normalised once.
#[derive(Debug, Clone, PartialEq)]
pub struct Needle {
    /// Lower-cased, whitespace runs collapsed to one `' '`, trimmed.
    folded: Vec<char>,
}

impl Needle {
    /// `None` when the query is shorter than two characters once trimmed
    /// (one letter would match half the words in every transcript).
    pub fn new(query: &str) -> Option<Self> {
        let mut folded: Vec<char> = Vec::new();
        for word in query.split_whitespace() {
            if !folded.is_empty() {
                folded.push(' ');
            }
            for c in word.chars() {
                folded.extend(c.to_lowercase());
            }
        }
        let letters = folded.iter().filter(|c| **c != ' ').count();
        (letters >= 2).then_some(Self { folded })
    }
}

/// One character of the text, with where it sits.
struct Orig {
    start: usize,
    end: usize,
    c: char,
}

/// Byte ranges of every whole-name occurrence of `needle` in `text`.
pub fn find_all(text: &str, needle: &Needle) -> Vec<std::ops::Range<usize>> {
    if text.is_empty() {
        return vec![];
    }
    let orig: Vec<Orig> = text
        .char_indices()
        .map(|(i, c)| Orig { start: i, end: i + c.len_utf8(), c })
        .collect();
    // The folded text: (folded char, index of the original char it came from).
    let hay: Vec<(char, usize)> = orig
        .iter()
        .enumerate()
        .flat_map(|(idx, o)| o.c.to_lowercase().map(move |f| (f, idx)))
        .collect();

    let first_alnum = needle.folded.first().is_some_and(|c| c.is_alphanumeric());
    let last_alnum = needle.folded.last().is_some_and(|c| c.is_alphanumeric());

    let mut out = Vec::new();
    let mut i = 0;
    while i < hay.len() {
        // A match starts on the first folded char of an original char.
        if i > 0 && hay[i - 1].1 == hay[i].1 {
            i += 1;
            continue;
        }
        let Some(end) = match_at(&hay, i, &needle.folded) else {
            i += 1;
            continue;
        };
        // ...and ends on the last folded char of one.
        if end < hay.len() && hay[end].1 == hay[end - 1].1 {
            i += 1;
            continue;
        }
        let first = hay[i].1;
        let last = hay[end - 1].1;
        let before_ok = !first_alnum || first == 0 || !orig[first - 1].c.is_alphanumeric();
        let after_ok = !last_alnum || last + 1 >= orig.len() || !orig[last + 1].c.is_alphanumeric();
        if before_ok && after_ok {
            out.push(orig[first].start..orig[last].end);
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// Index one past the last folded char matched when `needle` matches `hay`
/// starting at `i`.
fn match_at(hay: &[(char, usize)], i: usize, needle: &[char]) -> Option<usize> {
    let mut k = i;
    for &n in needle {
        if n == ' ' {
            if k >= hay.len() || !hay[k].0.is_whitespace() {
                return None;
            }
            while k < hay.len() && hay[k].0.is_whitespace() {
                k += 1;
            }
        } else {
            if k >= hay.len() || hay[k].0 != n {
                return None;
            }
            k += 1;
        }
    }
    Some(k)
}

/// How many times the name occurs in `text`.
pub fn count(text: &str, needle: &Needle) -> usize {
    find_all(text, needle).len()
}

pub fn contains(text: &str, needle: &Needle) -> bool {
    count(text, needle) > 0
}

/// `text` with every occurrence of the name replaced by [`MARKER`], and how
/// many there were.
pub fn scrub(text: &str, needle: &Needle) -> (String, usize) {
    let hits = find_all(text, needle);
    if hits.is_empty() {
        return (text.to_string(), 0);
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for r in &hits {
        out.push_str(&text[at..r.start]);
        out.push_str(MARKER);
        at = r.end;
    }
    out.push_str(&text[at..]);
    (out, hits.len())
}

fn scrub_value(value: &mut Value, needle: &Needle) -> usize {
    match value {
        Value::String(s) => {
            let (next, n) = scrub(s, needle);
            if n > 0 {
                *s = next;
            }
            n
        }
        Value::Array(items) => items.iter_mut().map(|v| scrub_value(v, needle)).sum(),
        Value::Object(map) => map.values_mut().map(|v| scrub_value(v, needle)).sum(),
        _ => 0,
    }
}

/// Like [`scrub`] for a text column that holds JSON (an outcome, a webhook
/// payload, consent participants): every string value is scrubbed, so the JSON
/// stays valid whatever the name contains. Text that is not JSON is scrubbed
/// as plain text. Unchanged (byte for byte) when the name does not occur.
pub fn scrub_json_text(text: &str, needle: &Needle) -> (String, usize) {
    match serde_json::from_str::<Value>(text) {
        Ok(mut value) => {
            let n = scrub_value(&mut value, needle);
            if n == 0 {
                (text.to_string(), 0)
            } else {
                (serde_json::to_string(&value).unwrap_or_else(|_| text.to_string()), n)
            }
        }
        Err(_) => scrub(text, needle),
    }
}

/// Scrubs a parsed JSON document in place; returns the occurrences replaced.
pub fn scrub_json_value(value: &mut Value, needle: &Needle) -> usize {
    scrub_value(value, needle)
}

/// A file or folder name with the name taken out, or `None` when it does not
/// contain it. Path separators and other characters a file name cannot hold
/// never come from the marker, so the result is safe as one path component.
pub fn scrub_file_name(name: &str, needle: &Needle) -> Option<String> {
    let (next, n) = scrub(name, needle);
    (n > 0).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(q: &str) -> Needle {
        Needle::new(q).unwrap()
    }

    #[test]
    fn too_short_queries_are_refused() {
        assert!(Needle::new("").is_none());
        assert!(Needle::new(" a ").is_none());
        assert!(Needle::new("  ").is_none());
        assert!(Needle::new("Al").is_some());
    }

    #[test]
    fn matches_whole_words_only() {
        let needle = n("Bergman");
        assert_eq!(count("Bergman said so", &needle), 1);
        assert_eq!(count("Bergmann said so", &needle), 0);
        assert_eq!(count("Sbergman", &needle), 0);
        assert_eq!(count("Bergman's plan, Bergman.", &needle), 2);
        assert_eq!(count("Anna-Bergman", &needle), 1);
        assert_eq!(count("(Bergman)", &needle), 1);
    }

    #[test]
    fn folds_case_across_unicode() {
        assert_eq!(count("Hej SØREN og søren", &n("Søren")), 2);
        assert_eq!(count("ÅSE sagde det", &n("åse")), 1);
        assert_eq!(count("Ärlich, ÄRLICH", &n("ärlich")), 2);
        assert_eq!(count("Zoë og ZOË", &n("zoë")), 2);
        assert_eq!(count("Hélène a dit", &n("HÉLÈNE")), 1);
        assert_eq!(count("Müller, MÜLLER, müller", &n("Müller")), 3);
        // Unaccented is a different word, not a match.
        assert_eq!(count("Soren", &n("Søren")), 0);
    }

    #[test]
    fn multi_word_names_ignore_whitespace_shape() {
        let needle = n("  Anna   Bergman ");
        assert_eq!(count("Anna Bergman", &needle), 1);
        assert_eq!(count("anna\n bergman", &needle), 1);
        assert_eq!(count("Anna", &needle), 0);
        assert_eq!(count("AnnaBergman", &needle), 0);
    }

    #[test]
    fn scrubs_every_occurrence_and_counts() {
        let (out, hits) = scrub("Søren met SØREN. Sørensen stayed.", &n("Søren"));
        assert_eq!(out, "[removed] met [removed]. Sørensen stayed.");
        assert_eq!(hits, 2);
        let (same, none) = scrub("nothing here", &n("Søren"));
        assert_eq!((same.as_str(), none), ("nothing here", 0));
    }

    #[test]
    fn byte_offsets_survive_multibyte_text() {
        let (out, hits) = scrub("æøå Åse æøå", &n("åse"));
        assert_eq!(out, "æøå [removed] æøå");
        assert_eq!(hits, 1);
    }

    #[test]
    fn json_text_stays_valid_and_untouched_when_absent() {
        let needle = n("Bergman");
        let raw = r#"{"markdown":"Bergman agreed","n":3,"list":["a","Bergman"]}"#;
        let (out, hits) = scrub_json_text(raw, &needle);
        assert_eq!(hits, 2);
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["markdown"], "[removed] agreed");
        assert_eq!(v["list"][1], "[removed]");
        assert_eq!(v["n"], 3);

        let (unchanged, zero) = scrub_json_text(raw.replace("Bergman", "X").as_str(), &needle);
        assert_eq!(zero, 0);
        assert_eq!(unchanged, raw.replace("Bergman", "X"));

        // Not JSON: plain text.
        let (plain, one) = scrub_json_text("Bergman: hi", &needle);
        assert_eq!((plain.as_str(), one), ("[removed]: hi", 1));
    }

    #[test]
    fn file_names() {
        assert_eq!(scrub_file_name("Møde med Bergman", &n("Bergman")).as_deref(), Some("Møde med [removed]"));
        assert_eq!(scrub_file_name("audio.mp4", &n("Bergman")), None);
    }
}
