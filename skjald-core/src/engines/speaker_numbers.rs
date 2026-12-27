//! The numbers behind a speaker-detection run, written to the diagnostics log (`diag`) and the app log, so that "why did
//! this meeting get three speakers" can be answered afterwards: which path ran (this device or Cloud), the count asked
//! for and the count kept, the seconds of speech per voice, the scores between voices and the best score against the
//! saved voice prints.
//!
//! **Numbers only.** A voice is `v0`, `v1` (the clustering's own id) or Cloud's `S1`, `S2`. No audio, no embeddings, no
//! voice-print contents, no names and no meeting text reach a line. Nothing here changes how voices are counted.

use crate::engines::diarization::INTRA_MEETING_MERGE_THRESHOLD;
use crate::engines::voiceprint;
use log::info;
use std::collections::HashMap;

/// Voices named in one line before "+N more" (a line is cut at `diag::MAX_LINE` characters).
const MAX_VOICES_LISTED: usize = 8;
/// Pairs of voices named in one line, highest score first.
const MAX_PAIRS_LISTED: usize = 6;

/// What one clustering looked like: speech per voice and how alike the voices sound.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VoiceStats {
    /// Seconds of speech per voice, most first.
    pub seconds: Vec<(String, f32)>,
    /// Cosine score of each pair of voices that both have an embedding, highest first.
    pub scores: Vec<(String, String, f32)>,
    /// Voices with too little speech to have an embedding, so no score.
    pub without_embedding: usize,
}

impl VoiceStats {
    /// From the clustering's own output: `(start, end, cluster id)` segments and the embedding per cluster.
    pub fn of_clusters(segments: &[(f32, f32, i32)], embeddings: &HashMap<i32, Vec<f32>>) -> Self {
        let mut seconds: HashMap<i32, f32> = HashMap::new();
        for (start, end, voice) in segments {
            *seconds.entry(*voice).or_default() += (end - start).max(0.0);
        }
        let seconds = seconds.into_iter().map(|(voice, s)| (format!("v{voice}"), s)).collect();
        let embeddings = embeddings.iter().map(|(voice, e)| (format!("v{voice}"), e.as_slice())).collect();
        Self::from_parts(seconds, embeddings)
    }

    /// From any labelled seconds and embeddings (Cloud's voices are `S1`, `S2`).
    pub fn from_parts(mut seconds: Vec<(String, f32)>, mut embeddings: Vec<(String, &[f32])>) -> Self {
        seconds.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        embeddings.sort_by(|a, b| a.0.cmp(&b.0));
        let mut scores = Vec::new();
        for (i, (a, ea)) in embeddings.iter().enumerate() {
            for (b, eb) in embeddings.iter().skip(i + 1) {
                scores.push((a.clone(), b.clone(), voiceprint::cosine_similarity(ea, eb)));
            }
        }
        scores.sort_by(|x, y| y.2.total_cmp(&x.2).then_with(|| x.0.cmp(&y.0)).then_with(|| x.1.cmp(&y.1)));
        let without_embedding = seconds.iter().filter(|(label, _)| !embeddings.iter().any(|(l, _)| l == label)).count();
        VoiceStats { seconds, scores, without_embedding }
    }

    pub fn voices(&self) -> usize {
        self.seconds.len()
    }

    fn seconds_text(&self) -> String {
        if self.seconds.is_empty() {
            return "no voices".to_string();
        }
        let mut parts: Vec<String> = self.seconds.iter().take(MAX_VOICES_LISTED).map(|(v, s)| format!("{v} {s:.1}s")).collect();
        if self.seconds.len() > MAX_VOICES_LISTED {
            parts.push(format!("+{} more", self.seconds.len() - MAX_VOICES_LISTED));
        }
        parts.join(", ")
    }

    fn scores_text(&self) -> String {
        if self.scores.is_empty() {
            return "none (fewer than two voices had enough speech for a score)".to_string();
        }
        let mut parts: Vec<String> = self.scores.iter().take(MAX_PAIRS_LISTED).map(|(a, b, s)| format!("{a}-{b} {s:.2}")).collect();
        if self.scores.len() > MAX_PAIRS_LISTED {
            parts.push(format!("+{} more", self.scores.len() - MAX_PAIRS_LISTED));
        }
        if self.without_embedding > 0 {
            parts.push(format!("{} voice(s) too short for a score", self.without_embedding));
        }
        parts.join(", ")
    }
}

fn asked_text(asked: Option<i64>) -> String {
    match asked {
        Some(n) if n > 0 => n.to_string(),
        _ => "auto".to_string(),
    }
}

fn line(path: &str, text: &str) {
    let message = format!("speakers [{path}] {text}");
    info!("{message}");
    crate::diag::note("speakers", &message);
}

/// The count a device run was held to, for the log: the person's number, else (Auto) the calendar-invitee cap the sliver
/// step folds down to, else `-1` (Auto). Same rule as the Cloud job's `speakerCount`, so both paths read one number.
pub fn device_asked(num_clusters: i32, speaker_cap: Option<usize>) -> i32 {
    if num_clusters > 0 {
        num_clusters
    } else {
        speaker_cap.and_then(|c| i32::try_from(c).ok()).unwrap_or(-1)
    }
}

/// One run of on-device clustering: `asked` is the count the run was held to (see [`device_asked`]; `-1` or less is Auto), `found` what
/// the clustering returned, `merged_voices` how many voices were left after merging look-alikes, and `kept` what was
/// left after folding slivers.
pub fn note_device_run(asked: i32, found: &VoiceStats, merged_voices: usize, kept: &VoiceStats) {
    line(
        "device",
        &format!(
            "count: asked for {}, found {}, {} after merging voices scoring {:.2} or more, {} kept after folding slivers",
            asked_text(Some(asked as i64)),
            found.voices(),
            merged_voices,
            INTRA_MEETING_MERGE_THRESHOLD,
            kept.voices()
        ),
    );
    line("device", &format!("speech per voice, found: {}", found.seconds_text()));
    line("device", &format!("scores between found voices: {}", found.scores_text()));
    line("device", &format!("speech per voice, kept: {}", kept.seconds_text()));
}

/// One Cloud result: `asked` is the count sent with the job (None is Auto), `stats` the voices the service returned
/// (seconds from the lines it labelled, scores from the embeddings it sent), `best` the best score of each voice against
/// the saved voice prints (None when there was nothing to compare with) and `compared` how many saved prints that was.
pub fn note_cloud_run(asked: Option<u32>, stats: &VoiceStats, best: &[(String, f32)], compared: usize) {
    line("cloud", &format!("count: asked for {}, the service returned {} voices", asked_text(asked.map(i64::from)), stats.voices()));
    line("cloud", &format!("speech per voice: {}", stats.seconds_text()));
    line("cloud", &format!("scores between voices: {}", stats.scores_text()));
    if compared == 0 {
        line("cloud", "best score against saved voice prints: none compared (no voice has a print, or Remember voices is off)");
    } else {
        let parts: Vec<String> = best
            .iter()
            .take(MAX_VOICES_LISTED)
            .map(|(label, score)| {
                format!("{label} {score:.2} {}", if *score >= voiceprint::VOICE_MATCH_THRESHOLD { "match" } else { "no match" })
            })
            .collect();
        line(
            "cloud",
            &format!(
                "best score against {compared} saved voice prints (a match needs {:.2}): {}",
                voiceprint::VOICE_MATCH_THRESHOLD,
                if parts.is_empty() { "no voice had an embedding".to_string() } else { parts.join(", ") }
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_are_summed_per_voice_and_listed_most_first() {
        let segments = [(0.0, 10.0, 1), (10.0, 12.5, 0), (12.5, 20.0, 1), (20.0, 20.4, 2)];
        let stats = VoiceStats::of_clusters(&segments, &HashMap::new());
        assert_eq!(stats.voices(), 3);
        assert_eq!(stats.seconds_text(), "v1 17.5s, v0 2.5s, v2 0.4s");
        assert_eq!(stats.without_embedding, 3, "no embeddings were given");
    }

    #[test]
    fn scores_come_from_the_embeddings_highest_first() {
        let segments = [(0.0, 5.0, 0), (5.0, 10.0, 1), (10.0, 15.0, 2)];
        let mut embeddings = HashMap::new();
        embeddings.insert(0, vec![1.0, 0.0]);
        embeddings.insert(1, vec![1.0, 1.0]);
        embeddings.insert(2, vec![0.0, 1.0]);
        let stats = VoiceStats::of_clusters(&segments, &embeddings);
        assert_eq!(stats.scores.len(), 3);
        assert_eq!((stats.scores[0].0.as_str(), stats.scores[0].1.as_str()), ("v0", "v1"));
        assert!((stats.scores[0].2 - 0.707).abs() < 0.01);
        assert_eq!((stats.scores[2].0.as_str(), stats.scores[2].1.as_str()), ("v0", "v2"));
        assert!(stats.scores[2].2.abs() < 0.001);
        assert_eq!(stats.without_embedding, 0);
    }

    #[test]
    fn a_voice_with_no_embedding_is_counted_not_scored() {
        let segments = [(0.0, 5.0, 0), (5.0, 10.0, 1), (10.0, 11.0, 2)];
        let mut embeddings = HashMap::new();
        embeddings.insert(0, vec![1.0, 0.0]);
        embeddings.insert(1, vec![0.0, 1.0]);
        let stats = VoiceStats::of_clusters(&segments, &embeddings);
        assert_eq!(stats.scores.len(), 1);
        assert_eq!(stats.without_embedding, 1);
        assert!(stats.scores_text().ends_with("1 voice(s) too short for a score"));
    }

    #[test]
    fn one_voice_has_no_scores_and_says_so() {
        let stats = VoiceStats::of_clusters(&[(0.0, 30.0, 0)], &HashMap::from([(0, vec![1.0, 0.0])]));
        assert!(stats.scores.is_empty());
        assert!(stats.scores_text().starts_with("none"));
    }

    #[test]
    fn long_lists_are_cut_and_stay_inside_one_log_line() {
        let segments: Vec<(f32, f32, i32)> = (0..12).map(|i| (i as f32 * 10.0, i as f32 * 10.0 + 9.0, i)).collect();
        let embeddings: HashMap<i32, Vec<f32>> = (0..12).map(|i| (i, vec![1.0, i as f32])).collect();
        let stats = VoiceStats::of_clusters(&segments, &embeddings);
        assert!(stats.seconds_text().contains("+4 more"));
        assert!(stats.scores_text().contains("+60 more"));
        for text in [stats.seconds_text(), stats.scores_text()] {
            assert!(text.chars().count() + 60 < crate::diag::MAX_LINE, "a list must fit one log line: {text}");
        }
    }

    #[test]
    fn asked_for_reads_auto_for_nothing_or_a_non_count() {
        assert_eq!(asked_text(None), "auto");
        assert_eq!(asked_text(Some(-1)), "auto");
        assert_eq!(asked_text(Some(0)), "auto");
        assert_eq!(asked_text(Some(4)), "4");
    }

    #[test]
    fn device_asked_is_the_persons_number_else_the_invitee_cap_else_auto() {
        assert_eq!(device_asked(4, None), 4);
        assert_eq!(device_asked(-1, Some(3)), 3, "Auto with a two-invitee event: the cap the run folds to");
        assert_eq!(device_asked(-1, None), -1);
        assert_eq!(asked_text(Some(device_asked(-1, None) as i64)), "auto");
    }

    #[test]
    fn cloud_voices_are_labelled_as_the_service_labels_them() {
        let a = [1.0f32, 0.0];
        let b = [0.0f32, 1.0];
        let stats = VoiceStats::from_parts(
            vec![("S2".into(), 5.0), ("S1".into(), 40.0)],
            vec![("S1".into(), a.as_slice()), ("S2".into(), b.as_slice())],
        );
        assert_eq!(stats.seconds_text(), "S1 40.0s, S2 5.0s");
        assert_eq!(stats.scores_text(), "S1-S2 0.00");
    }
}
