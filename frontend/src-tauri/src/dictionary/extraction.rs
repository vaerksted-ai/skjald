use std::collections::HashMap;

/// Common English words that are capitalized by convention (sentence starts, "I", days,
/// etc.) rather than because they're proper nouns or jargon worth remembering.
const STOPWORDS: &[&str] = &[
    "the", "this", "that", "these", "those", "there", "here", "then", "than", "and", "but",
    "for", "with", "from", "into", "onto", "about", "after", "before", "when", "where", "what",
    "which", "while", "would", "could", "should", "shall", "will", "can", "cannot", "not",
    "yes", "okay", "well", "just", "like", "also", "very", "really", "actually", "basically",
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "january",
    "february", "march", "april", "june", "july", "august", "september", "october", "november",
    "december", "today", "tomorrow", "yesterday", "morning", "afternoon", "evening",
];

/// Extracts candidate vocabulary terms (names, jargon, acronyms) from free text using a
/// cheap heuristic - no NLP model involved, consistent with this being a local-first,
/// offline-capable app.
///
/// A token is kept if it's capitalized and repeats at least twice (repetition is what
/// distinguishes an actual proper noun from an ordinary word that merely started a
/// sentence), or if it's a short all-uppercase acronym (which may only be said once in a
/// short dictation snippet, so repetition isn't required).
pub fn extract_candidate_terms(text: &str) -> Vec<String> {
    let mut counts: HashMap<String, (u32, String)> = HashMap::new();

    for raw_token in text.split_whitespace() {
        let token = raw_token.trim_matches(|c: char| !c.is_alphanumeric());
        if token.len() < 3 {
            continue;
        }
        if !token.chars().next().is_some_and(|c| c.is_alphabetic()) {
            continue;
        }

        let lower = token.to_lowercase();
        if STOPWORDS.contains(&lower.as_str()) {
            continue;
        }

        let entry = counts.entry(lower).or_insert((0, token.to_string()));
        entry.0 += 1;
        // Keep the most common casing seen so far by preferring the first-seen spelling;
        // ties are broken by first occurrence, which is good enough for a heuristic.
    }

    let mut terms = Vec::new();
    for (_, (count, casing)) in counts {
        let is_all_caps_acronym =
            casing.len() <= 5 && casing.chars().all(|c| c.is_uppercase() || c.is_numeric());
        let is_capitalized = casing.chars().next().is_some_and(|c| c.is_uppercase());

        let keep = (is_capitalized && count >= 2) || (is_all_caps_acronym && count >= 1);
        if keep {
            terms.push(casing);
        }
    }

    terms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_repeated_proper_noun() {
        let text = "Let's ask Kubernetes about the deployment. Kubernetes handles that.";
        let terms = extract_candidate_terms(text);
        assert!(terms.contains(&"Kubernetes".to_string()));
    }

    #[test]
    fn rejects_single_occurrence_sentence_starter() {
        let text = "Please review the document before the meeting.";
        let terms = extract_candidate_terms(text);
        assert!(!terms.contains(&"Please".to_string()));
    }

    #[test]
    fn extracts_all_caps_acronym_at_frequency_one() {
        let text = "We should expose this over REST instead of SOAP.";
        let terms = extract_candidate_terms(text);
        assert!(terms.contains(&"REST".to_string()));
        assert!(terms.contains(&"SOAP".to_string()));
    }

    #[test]
    fn filters_stopwords() {
        let text = "Monday Monday Monday, today today.";
        let terms = extract_candidate_terms(text);
        assert!(terms.is_empty());
    }

    #[test]
    fn empty_input_returns_empty_vec() {
        assert!(extract_candidate_terms("").is_empty());
        assert!(extract_candidate_terms("   ").is_empty());
    }
}
