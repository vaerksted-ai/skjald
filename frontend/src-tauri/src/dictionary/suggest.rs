//! "Did it mean one of these?" for a line the engine was unsure of.
//!
//! No model: the word the engine was least sure of is fuzzy-matched (case-insensitive,
//! accent-folded, with a small phonetic normalisation so "Bergmann" meets "Bergman" and
//! "Berkman") against words this device already knows the user cares about - the
//! vocabulary, the people named in the session and across voices, tags and session
//! titles, and the capitalised words used elsewhere in the same session.
//!
//! The ranking and matching are pure ([`suggest`]); [`for_line`] only gathers candidates.

use crate::database::repositories::dictionary::DictionaryRepository;
use crate::database::repositories::speaker::ME_SPEAKER_ID;
use serde::Serialize;
use sqlx::SqlitePool;
use std::collections::HashMap;

/// At most this many alternatives are offered.
pub const MAX_OPTIONS: usize = 3;

/// A candidate must be at least this similar (0..1) to the heard word before any bonus.
const MIN_SIMILARITY: f32 = 0.6;

/// Where a candidate came from; a word the user put in the vocabulary is the most
/// likely thing they meant, a word that merely appears in the session the least.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Vocabulary,
    Name,
    Label,
    Session,
}

impl Source {
    fn bonus(self) -> f32 {
        match self {
            Source::Vocabulary => 0.20,
            Source::Name => 0.12,
            Source::Label => 0.06,
            Source::Session => 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub text: String,
    pub source: Source,
    /// How often it was seen (vocabulary frequency, uses in the session).
    pub weight: u32,
}

impl Candidate {
    pub fn new(text: impl Into<String>, source: Source, weight: u32) -> Self {
        Self { text: text.into(), source, weight }
    }
}

/// Lowercase, accents folded (Danish, German, French and common Latin letters), letters
/// and digits only.
fn fold(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'ø' | 'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ő' => out.push('o'),
            'å' | 'ä' | 'á' | 'à' | 'â' | 'ã' => out.push('a'),
            'æ' => out.push_str("ae"),
            'ü' | 'ú' | 'ù' | 'û' | 'ű' => out.push('u'),
            'ß' => out.push_str("ss"),
            'é' | 'è' | 'ê' | 'ë' | 'ę' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ç' | 'č' | 'ć' => out.push('c'),
            'ñ' | 'ń' => out.push('n'),
            'ý' | 'ÿ' => out.push('y'),
            'ł' => out.push('l'),
            'š' | 'ś' => out.push('s'),
            'ž' | 'ź' | 'ż' => out.push('z'),
            'ř' => out.push('r'),
            c if c.is_alphanumeric() => out.push(c),
            _ => {}
        }
    }
    out
}

/// A rough sound-alike key on an already folded word: spellings that a speech engine
/// swaps for one another (ph/f, ck/k, c/k, w/v, z/s, y/i, doubled letters) become the same.
fn phonetic(folded: &str) -> String {
    let mut s = folded.replace("ph", "f").replace("ck", "k").replace("sch", "sk");
    s = s
        .chars()
        .map(|c| match c {
            'c' | 'q' => 'k',
            'w' => 'v',
            'z' => 's',
            'y' => 'i',
            other => other,
        })
        .collect();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c == 'h' && i > 0 {
            continue;
        }
        if out.chars().last() != Some(c) {
            out.push(c);
        }
    }
    out
}

/// Edit distance with adjacent swaps counted as one edit (optimal string alignment),
/// over characters, not bytes.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (n, m) = (a.len(), b.len());
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=m {
        d[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[n][m]
}

fn ratio(a: &str, b: &str) -> f32 {
    let longest = a.chars().count().max(b.chars().count());
    if longest == 0 {
        return 0.0;
    }
    1.0 - edit_distance(a, b) as f32 / longest as f32
}

/// How alike two words sound and look, 0..1. `None` when they are too different to be
/// the same word (short words may differ by one letter at most).
pub fn similarity(heard: &str, other: &str) -> Option<f32> {
    let (a, b) = (fold(heard), fold(other));
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let plain = ratio(&a, &b);
    let sounds = ratio(&phonetic(&a), &phonetic(&b)) * 0.95;
    let score = plain.max(sounds);
    let shortest = a.chars().count().min(b.chars().count());
    if shortest <= 4 && edit_distance(&a, &b) > 1 {
        return None;
    }
    (score >= MIN_SIMILARITY).then_some(score)
}

fn words_of(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .collect()
}

/// Up to [`MAX_OPTIONS`] alternatives for `heard`, best first, each different from it
/// (ignoring case) and from each other. A vocabulary term is offered whole ("Bergman &
/// Co") when any of its words matches; a name, tag, title or session word is offered as
/// the word that matched.
pub fn suggest(heard: &str, candidates: &[Candidate]) -> Vec<String> {
    let heard = heard.trim();
    if heard.is_empty() {
        return Vec::new();
    }
    let heard_lower = heard.to_lowercase();

    // Best (score, text) per lowercase suggestion.
    let mut best: HashMap<String, (f32, String)> = HashMap::new();
    for candidate in candidates {
        let text = candidate.text.trim();
        if text.is_empty() {
            continue;
        }
        let words = words_of(text);
        let mut forms: Vec<(&str, &str)> = Vec::new(); // (what is compared, what is offered)
        if candidate.source == Source::Vocabulary {
            forms.push((text, text));
            if words.len() > 1 {
                forms.extend(words.iter().map(|w| (*w, text)));
            }
        } else {
            forms.extend(words.iter().map(|w| (*w, *w)));
        }
        for (compared, offered) in forms {
            if offered.to_lowercase() == heard_lower {
                continue;
            }
            let Some(sim) = similarity(heard, compared) else { continue };
            let seen_bonus = (candidate.weight.saturating_sub(1) as f32 * 0.02).min(0.06);
            let score = sim + candidate.source.bonus() + seen_bonus;
            let entry = best.entry(offered.to_lowercase()).or_insert((f32::MIN, offered.to_string()));
            if score > entry.0 {
                *entry = (score, offered.to_string());
            }
        }
    }

    let mut ranked: Vec<(f32, String)> = best.into_values().collect();
    ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.cmp(&b.1)));
    ranked.into_iter().take(MAX_OPTIONS).map(|(_, text)| text).collect()
}

/// What `api_line_suggestions` returns.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LineSuggestions {
    /// The word the engine was least sure of, as it wrote it; null when none is known.
    pub heard: Option<String>,
    /// Up to three words it may have meant, best first. Empty is normal.
    pub options: Vec<String>,
}

/// Capitalised words of a text (three letters or more, not a common capitalised word),
/// counted into `into`.
fn count_capitalised(text: &str, extra: u32, into: &mut HashMap<String, u32>) {
    for word in words_of(text) {
        let first_upper = word.chars().next().is_some_and(char::is_uppercase);
        if first_upper
            && word.chars().count() >= 3
            && !super::correction::is_stopword(word)
            && word.chars().any(char::is_alphabetic)
        {
            *into.entry(word.to_string()).or_insert(0) += 1 + extra;
        }
    }
}

/// Gathers the candidates for a meeting from the database.
pub async fn gather_candidates(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<Candidate>, sqlx::Error> {
    let mut out: Vec<Candidate> = Vec::new();

    for term in DictionaryRepository::list_all(pool).await? {
        out.push(Candidate::new(term.term, Source::Vocabulary, term.frequency.clamp(0, u32::MAX as i64) as u32));
    }

    // People: every named voice, and who the recording's consent record lists.
    let speakers: Vec<(String,)> = sqlx::query_as("SELECT display_name FROM speakers WHERE id != ?")
        .bind(ME_SPEAKER_ID)
        .fetch_all(pool)
        .await?;
    for (name,) in speakers {
        if !crate::api::session_commands::is_placeholder_name(&name) {
            out.push(Candidate::new(name, Source::Name, 1));
        }
    }
    let participants: Option<(String,)> = sqlx::query_as("SELECT participants FROM meeting_consent WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await?;
    if let Some((json,)) = participants {
        if let Ok(list) = serde_json::from_str::<Vec<serde_json::Value>>(&json) {
            for item in list {
                if let Some(name) = item.get("name").and_then(|n| n.as_str()) {
                    out.push(Candidate::new(name, Source::Name, 1));
                }
            }
        }
    }

    // Tags and the capitalised words of recent session titles.
    let tags: Vec<(String,)> = sqlx::query_as("SELECT name FROM tags").fetch_all(pool).await?;
    for (tag,) in tags {
        out.push(Candidate::new(tag, Source::Label, 1));
    }
    let titles: Vec<(String,)> = sqlx::query_as("SELECT title FROM meetings ORDER BY created_at DESC LIMIT 200")
        .fetch_all(pool)
        .await?;
    let mut title_words: HashMap<String, u32> = HashMap::new();
    for (title,) in titles {
        count_capitalised(&title, 0, &mut title_words);
    }
    out.extend(title_words.into_iter().map(|(w, n)| Candidate::new(w, Source::Label, n)));

    // The same session: capitalised words on its lines. What the user already corrected
    // counts double, being the spelling they chose.
    let mut session_words: HashMap<String, u32> = HashMap::new();
    let lines: Vec<(String,)> = sqlx::query_as("SELECT transcript FROM transcripts WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;
    for (text,) in lines {
        count_capitalised(&text, 0, &mut session_words);
    }
    let corrected: Vec<(String,)> =
        sqlx::query_as("SELECT text FROM transcript_edits WHERE meeting_id = ? AND text IS NOT NULL")
            .bind(meeting_id)
            .fetch_all(pool)
            .await?;
    for (text,) in corrected {
        count_capitalised(&text, 1, &mut session_words);
    }
    out.extend(session_words.into_iter().map(|(w, n)| Candidate::new(w, Source::Session, n)));

    Ok(out)
}

/// The engine's uncertain word for a line, and what it may have meant.
pub async fn for_line(pool: &SqlitePool, meeting_id: &str, line_id: &str) -> Result<LineSuggestions, sqlx::Error> {
    let stored = crate::database::repositories::transcript_confidence::for_line(pool, meeting_id, line_id).await?;
    let heard = stored.and_then(|s| s.uncertain_word).filter(|w| !w.trim().is_empty());
    let Some(heard) = heard else {
        return Ok(LineSuggestions { heard: None, options: Vec::new() });
    };
    let candidates = gather_candidates(pool, meeting_id).await?;
    let options = suggest(&heard, &candidates);
    Ok(LineSuggestions { heard: Some(heard), options })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use chrono::Utc;

    fn vocab(t: &str) -> Candidate {
        Candidate::new(t, Source::Vocabulary, 1)
    }

    #[test]
    fn the_design_example_ranks_the_vocabulary_term_first() {
        let candidates = [
            vocab("Bergman & Co"),
            Candidate::new("Berkman", Source::Session, 1),
            Candidate::new("Bergmann", Source::Session, 3),
            Candidate::new("Roadmap", Source::Session, 5),
        ];
        // "Bergmann" is what was heard, so it is never offered back.
        assert_eq!(suggest("Bergmann", &candidates), vec!["Bergman & Co", "Berkman"]);
    }

    #[test]
    fn never_offers_the_heard_word_in_any_case() {
        let candidates = [vocab("BERGMANN"), Candidate::new("bergmann", Source::Session, 9)];
        assert!(suggest("Bergmann", &candidates).is_empty());
    }

    #[test]
    fn nothing_close_is_an_empty_list_not_an_error() {
        assert!(suggest("Bergmann", &[vocab("Zebra"), vocab("Quarterly")]).is_empty());
        assert!(suggest("Bergmann", &[]).is_empty());
        assert!(suggest("   ", &[vocab("Bergman")]).is_empty());
    }

    #[test]
    fn matching_ignores_case_and_accents_and_counts_letters_not_bytes() {
        assert!(similarity("bjorn", "Bjørn").unwrap() > 0.99);
        assert!(similarity("Soren", "Søren").unwrap() > 0.99);
        assert!(similarity("Mette", "Metta").is_some());
        // "æ" is one letter that stands for two sounds: one edit, not three.
        assert!(similarity("Aeble", "Æble").unwrap() > 0.99);
    }

    #[test]
    fn spellings_that_sound_alike_meet() {
        assert!(similarity("Philip", "Filip").unwrap() > 0.9);
        assert!(similarity("Bergmann", "Bergman").unwrap() > 0.9);
        assert!(similarity("Kristian", "Christian").is_some());
    }

    #[test]
    fn short_words_may_differ_by_one_letter_at_most() {
        assert!(similarity("Ole", "Olaf").is_none()); // two edits on a short word
        assert!(similarity("Ole", "Olé").is_some());
        assert!(similarity("Anna", "Anne").is_some());
    }

    #[test]
    fn at_most_three_ranked_and_deduplicated() {
        let candidates = [
            vocab("Bergman"),
            Candidate::new("bergman", Source::Session, 1), // same word, different case
            Candidate::new("Bergen", Source::Name, 1),
            Candidate::new("Berkman", Source::Label, 1),
            Candidate::new("Bergmans", Source::Session, 1),
            Candidate::new("Berghman", Source::Session, 1),
        ];
        let got = suggest("Bergmann", &candidates);
        assert_eq!(got.len(), MAX_OPTIONS);
        assert_eq!(got[0], "Bergman");
        let lower: Vec<String> = got.iter().map(|s| s.to_lowercase()).collect();
        let mut unique = lower.clone();
        unique.dedup();
        assert_eq!(lower, unique);
    }

    #[test]
    fn a_name_is_offered_as_the_word_that_matched() {
        let got = suggest("Metta", &[Candidate::new("Mette Sørensen", Source::Name, 1)]);
        assert_eq!(got, vec!["Mette"]);
    }

    #[test]
    fn a_vocabulary_term_beats_an_equally_close_session_word() {
        let got = suggest("Skjold", &[Candidate::new("Skjald", Source::Session, 1), vocab("Skjald")]);
        assert_eq!(got, vec!["Skjald"]);
        let got = suggest("Skjold", &[Candidate::new("Skjalt", Source::Session, 1), vocab("Skjald")]);
        assert_eq!(got[0], "Skjald");
    }

    #[tokio::test]
    async fn a_line_without_an_uncertain_word_has_no_suggestions() {
        let pool = test_pool().await;
        let now = Utc::now();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'Standup', ?, ?)")
            .bind(now)
            .bind(now)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time) VALUES ('l1', 'm1', 'hello', 't', 1.0)")
            .execute(&pool)
            .await
            .unwrap();
        let got = for_line(&pool, "m1", "l1").await.unwrap();
        assert_eq!(got, LineSuggestions { heard: None, options: vec![] });
        assert_eq!(for_line(&pool, "m1", "nope").await.unwrap().heard, None);
    }

    #[tokio::test]
    async fn suggestions_draw_on_the_vocabulary_people_tags_and_the_session() {
        let pool = test_pool().await;
        let now = Utc::now();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'Bergman kickoff', ?, ?)")
            .bind(now)
            .bind(now)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, confidence, uncertain_word, uncertain_start, uncertain_end) VALUES
             ('l1', 'm1', 'We signed with Bergmann.', 't', 1.0, 0.3, 'Bergmann', 15, 23),
             ('l2', 'm1', 'Berkman will call Mette tomorrow.', 't', 5.0, NULL, NULL, NULL, NULL)",
        )
        .execute(&pool)
        .await
        .unwrap();
        crate::database::repositories::dictionary::DictionaryRepository::record_correction(&pool, "Bergman & Co", "Bergmann", "correction")
            .await
            .unwrap();

        let got = for_line(&pool, "m1", "l1").await.unwrap();
        assert_eq!(got.heard.as_deref(), Some("Bergmann"));
        assert_eq!(got.options.first().map(String::as_str), Some("Bergman & Co"));
        assert!(got.options.iter().any(|o| o == "Berkman"), "{:?}", got.options);
        assert!(!got.options.iter().any(|o| o == "Bergmann"));
        assert!(got.options.len() <= MAX_OPTIONS);
    }
}
