use std::collections::HashMap;

use serde::Serialize;
use whatlang::{detect, Detector, Lang};

use super::text::language_name_from_code;

const MIN_MEANINGFUL_CHARS: usize = 20;
const MIN_RELIABLE_CONFIDENCE: f64 = 0.25;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SummaryLanguageDetectionReason {
    Detected,
    Tie,
    LowConfidence,
    Unsupported,
    Empty,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SummaryLanguageDetection {
    pub language: Option<String>,
    pub reason: SummaryLanguageDetectionReason,
}

pub fn detect_summary_language(transcript_texts: &[String]) -> SummaryLanguageDetection {
    let mut weights: HashMap<&'static str, usize> = HashMap::new();
    let mut saw_meaningful_text = false;
    let mut saw_low_confidence = false;
    let mut saw_unsupported = false;

    for text in transcript_texts {
        let cleaned = text.trim();
        let meaningful_chars = meaningful_char_count(cleaned);
        if meaningful_chars < MIN_MEANINGFUL_CHARS {
            continue;
        }
        saw_meaningful_text = true;

        let Some(info) = detect(cleaned) else {
            saw_low_confidence = true;
            continue;
        };

        if !info.is_reliable() && info.confidence() < MIN_RELIABLE_CONFIDENCE {
            saw_low_confidence = true;
            continue;
        }

        let Some(code) = summary_code_from_whatlang(info.lang()) else {
            saw_unsupported = true;
            continue;
        };
        if language_name_from_code(code).is_none() {
            saw_unsupported = true;
            continue;
        }

        *weights.entry(code).or_insert(0) += meaningful_chars;
    }

    if weights.is_empty() {
        return SummaryLanguageDetection {
            language: None,
            reason: if !saw_meaningful_text {
                SummaryLanguageDetectionReason::Empty
            } else if saw_low_confidence {
                SummaryLanguageDetectionReason::LowConfidence
            } else if saw_unsupported {
                SummaryLanguageDetectionReason::Unsupported
            } else {
                SummaryLanguageDetectionReason::LowConfidence
            },
        };
    }

    summarize_weighted_detection(weights)
}

/// The main language of a transcript among the few languages the speech engine heard ("da" and "en").
///
/// Each line is judged on its own, but only between `allowed` (so Danish is never mistaken for Norwegian),
/// and counts for its letters; the language with the most letters is the main one. Lines under
/// `MIN_MEANINGFUL_CHARS` letters and lines that cannot be told apart are left out, as in
/// `detect_summary_language`. `None` when nothing settles it or two languages tie.
pub fn main_language_among(transcript_texts: &[String], allowed: &[String]) -> Option<String> {
    let langs: Vec<Lang> = Lang::all()
        .iter()
        .copied()
        .filter(|lang| summary_code_from_whatlang(*lang).is_some_and(|code| allowed.iter().any(|a| a == code)))
        .collect();
    if langs.len() < 2 {
        return None;
    }
    let detector = Detector::with_allowlist(langs);
    let mut weights: HashMap<&'static str, usize> = HashMap::new();
    for text in transcript_texts {
        let cleaned = text.trim();
        let letters = meaningful_char_count(cleaned);
        if letters < MIN_MEANINGFUL_CHARS {
            continue;
        }
        let Some(info) = detector.detect(cleaned) else { continue };
        if !info.is_reliable() && info.confidence() < MIN_RELIABLE_CONFIDENCE {
            continue;
        }
        if let Some(code) = summary_code_from_whatlang(info.lang()) {
            *weights.entry(code).or_insert(0) += letters;
        }
    }
    if weights.is_empty() {
        return None;
    }
    summarize_weighted_detection(weights).language
}

fn summarize_weighted_detection(
    weights: HashMap<&'static str, usize>,
) -> SummaryLanguageDetection {
    let mut best: Option<(&'static str, usize)> = None;
    let mut tied = false;

    for (code, weight) in weights {
        match best {
            None => {
                best = Some((code, weight));
                tied = false;
            }
            Some((_, best_weight)) if weight > best_weight => {
                best = Some((code, weight));
                tied = false;
            }
            Some((_, best_weight)) if weight == best_weight => {
                tied = true;
            }
            _ => {}
        }
    }

    if tied {
        SummaryLanguageDetection {
            language: None,
            reason: SummaryLanguageDetectionReason::Tie,
        }
    } else {
        SummaryLanguageDetection {
            language: best.map(|(code, _)| code.to_string()),
            reason: SummaryLanguageDetectionReason::Detected,
        }
    }
}

fn meaningful_char_count(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphabetic()).count()
}

fn summary_code_from_whatlang(lang: Lang) -> Option<&'static str> {
    match lang {
        Lang::Eng => Some("en"),
        Lang::Cmn => Some("zh"),
        Lang::Deu => Some("de"),
        Lang::Spa => Some("es"),
        Lang::Rus => Some("ru"),
        Lang::Kor => Some("ko"),
        Lang::Fra => Some("fr"),
        Lang::Jpn => Some("ja"),
        Lang::Por => Some("pt"),
        Lang::Ita => Some("it"),
        Lang::Nld => Some("nl"),
        Lang::Pol => Some("pl"),
        Lang::Ara => Some("ar"),
        Lang::Hin => Some("hi"),
        Lang::Tam => Some("ta"),
        Lang::Tur => Some("tr"),
        Lang::Vie => Some("vi"),
        Lang::Tha => Some("th"),
        Lang::Ind => Some("id"),
        Lang::Swe => Some("sv"),
        Lang::Ces => Some("cs"),
        Lang::Dan => Some("da"),
        Lang::Fin => Some("fi"),
        Lang::Ell => Some("el"),
        Lang::Heb => Some("he"),
        Lang::Hun => Some("hu"),
        Lang::Nob => Some("no"),
        Lang::Ron => Some("ro"),
        Lang::Ukr => Some("uk"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn transcript_summary_language_detects_english() {
        let texts = strings(&[
            "The team reviewed the roadmap, discussed release blockers, and agreed on the next engineering milestones.",
        ]);

        assert_eq!(detect_summary_language(&texts).language, Some("en".to_string()));
    }

    #[test]
    fn transcript_summary_language_detects_chinese() {
        let texts = strings(&[
            "团队讨论了产品路线图、发布风险以及下一阶段的工程计划，并确认了后续负责人。",
        ]);

        assert_eq!(detect_summary_language(&texts).language, Some("zh".to_string()));
    }

    #[test]
    fn transcript_summary_language_uses_weighted_dominant_language() {
        let texts = strings(&[
            "团队讨论了产品路线图、发布风险以及下一阶段的工程计划，并确认了后续负责人。",
            "The team spent most of the meeting reviewing launch risks, customer feedback, engineering follow-ups, staffing constraints, and the next release timeline.",
            "The group also assigned owners for documentation, QA verification, support readiness, and deployment communications.",
        ]);

        assert_eq!(detect_summary_language(&texts).language, Some("en".to_string()));
    }

    #[test]
    fn a_danish_meeting_with_english_words_is_mainly_danish() {
        let texts = strings(&[
            "Vi skal have kigget på sagen om børnehaven inden fredag, så borgeren får svar i tide.",
            "Jeg har talt med kollegaen i visitationen, og han mener at vi kan tage det på næste møde.",
            "Det er en deadline vi ikke kan flytte, så vi sætter det i kalenderen med det samme.",
            "Okay, so let's move on to the next point on the agenda.",
        ]);
        let heard = strings(&["da", "en"]);

        assert_eq!(main_language_among(&texts, &heard), Some("da".to_string()));
    }

    #[test]
    fn an_english_meeting_with_a_few_danish_words_is_mainly_english() {
        let texts = strings(&[
            "The team reviewed the roadmap, discussed release blockers, and agreed on the next engineering milestones.",
            "We also talked about how the customer feedback should reach the people who plan the next release.",
            "Jeg tror det er en god idé at vi starter allerede i morgen.",
        ]);
        let heard = strings(&["en", "da"]);

        assert_eq!(main_language_among(&texts, &heard), Some("en".to_string()));
    }

    #[test]
    fn main_language_among_gives_nothing_when_it_cannot_decide() {
        let heard = strings(&["da", "en"]);
        assert_eq!(main_language_among(&strings(&["ok", "ja", "fint"]), &heard), None);
        assert_eq!(main_language_among(&[], &heard), None);
        // Fewer than two heard languages that the detector knows: nothing to choose between.
        assert_eq!(main_language_among(&strings(&["Vi skal have kigget på sagen om børnehaven."]), &strings(&["da"])), None);
    }

    #[test]
    fn transcript_summary_language_reports_tie_reason() {
        let result = summarize_weighted_detection(HashMap::from([("en", 40), ("es", 40)]));

        assert_eq!(result.language, None);
        assert_eq!(result.reason, SummaryLanguageDetectionReason::Tie);
    }

    #[test]
    fn transcript_summary_language_returns_none_for_short_or_unsupported_text() {
        let texts = strings(&["ok", "12345", "..."]);

        assert_eq!(detect_summary_language(&texts).language, None);
    }

    #[test]
    fn transcript_summary_language_never_returns_unsupported_summary_code() {
        for lang in Lang::all() {
            if let Some(code) = summary_code_from_whatlang(*lang) {
                assert!(
                    language_name_from_code(code).is_some(),
                    "mapped unsupported summary language code {code}"
                );
            }
        }
    }
}
