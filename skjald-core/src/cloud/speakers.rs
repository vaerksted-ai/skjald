//! Speakers for a meeting that Skjald Cloud processed.
//!
//! The service finds the voices (same models as `diarization.rs`) and sends one averaged embedding
//! per voice. Naming them is done here, on the device, with the SAME rule the on-device
//! diarization uses (`diarization::find_best_voice_match`, which is private, so it is repeated
//! here with the same constants from `voiceprint`):
//!
//! * a voice whose embedding is at least `voiceprint::VOICE_MATCH_THRESHOLD` (cosine) close to the
//!   print of a speaker who has one (a voice someone named) is that speaker, and reinforces the print;
//! * any other voice becomes a new unnamed "Speaker N". A sample of its embedding is kept (not
//!   activated) so that naming it later activates it, exactly as the online-meeting path of the
//!   local pipeline does; it gets no averaged voice print, so it is never matched in a later meeting
//!   until someone names it;
//! * Settings › Privacy › "Remember voices" off: nothing is matched and nothing is stored, every
//!   voice is an anonymous "Speaker N" in this meeting.
//!
//! Voice prints never leave the device: only the service's embeddings come in. Idempotent: only
//! lines that have no speaker yet are assigned, so a repeated job neither duplicates speakers nor
//! overwrites a person's corrections. A result with no speakers (or null labels) leaves the meeting
//! without speakers, like a meeting of one voice.

use crate::engines::speaker_numbers::{note_cloud_run, VoiceStats};
use crate::engines::voiceprint;
use super::processing::{CloudSpeaker, ResultLine};
use crate::database::models::Speaker;
use crate::database::repositories::speaker::SpeakersRepository;
use crate::database::repositories::speaker_embeddings::SpeakerEmbeddingsRepository;
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// How long a stored sample of a voice nobody named is kept (same as the local pipeline).
const UNNAMED_SAMPLE_DAYS: i64 = 30;

/// A line's time span (seconds) and the cloud label (`S1`...) of who said it.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeakerLine {
    pub start: f64,
    pub end: f64,
    pub speaker: Option<String>,
}

pub fn speaker_lines(lines: &[ResultLine]) -> Vec<SpeakerLine> {
    lines
        .iter()
        .filter(|l| !l.text.trim().is_empty())
        .map(|l| SpeakerLine { start: l.start, end: l.end, speaker: l.speaker.clone().filter(|s| !s.trim().is_empty()) })
        .collect()
}

/// A stored row to match: `(id, audio_start_time, audio_end_time)` in seconds.
pub type Row = (String, Option<f64>, Option<f64>);

/// A row further than this from every labelled line is left without a speaker.
const NEAREST_LINE_SECONDS: f64 = 1.5;

/// Pairs each stored row with the cloud label of the line it overlaps most (else the nearest line
/// by gap, within [`NEAREST_LINE_SECONDS`]). Rows without timing are skipped.
pub fn assign_rows(rows: &[Row], lines: &[SpeakerLine]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (id, start, end) in rows {
        let (Some(start), Some(end)) = (*start, *end) else { continue };
        let mut best: Option<(&str, f64)> = None;
        for line in lines {
            let Some(label) = line.speaker.as_deref() else { continue };
            let overlap = end.min(line.end) - start.max(line.start);
            if overlap > 0.0 && best.map_or(true, |(_, o)| overlap > o) {
                best = Some((label, overlap));
            }
        }
        if best.is_none() {
            let mut nearest: Option<(&str, f64)> = None;
            for line in lines {
                let Some(label) = line.speaker.as_deref() else { continue };
                // The gap between the two spans (never negative: an overlap was handled above).
                let distance = (line.start - end).max(start - line.end).max(0.0);
                if distance <= NEAREST_LINE_SECONDS && nearest.map_or(true, |(_, d)| distance < d) {
                    nearest = Some((label, distance));
                }
            }
            best = nearest.map(|(l, d)| (l, -d));
        }
        if let Some((label, _)) = best {
            out.push((id.clone(), label.to_string()));
        }
    }
    out
}

/// The enrolled speaker whose voice print is closest to `embedding`, with the score, whether or not it is close enough.
/// A different embedding model never compares.
fn closest<'a>(embedding: &[f32], model: &str, enrolled: &'a [Speaker]) -> Option<(&'a Speaker, f32)> {
    if embedding.is_empty() || (!model.is_empty() && model != voiceprint::EMBEDDING_MODEL_NAME) {
        return None;
    }
    let mut best: Option<(&Speaker, f32)> = None;
    for speaker in enrolled {
        let Some(blob) = speaker.voiceprint.as_ref() else { continue };
        if speaker.embedding_model.as_deref().map_or(false, |m| m != voiceprint::EMBEDDING_MODEL_NAME) {
            continue;
        }
        let Ok(stored) = voiceprint::blob_to_embedding(blob) else { continue };
        let score = voiceprint::cosine_similarity(embedding, &stored);
        if best.map_or(true, |(_, b)| score > b) {
            best = Some((speaker, score));
        }
    }
    best
}

/// The enrolled speaker whose voice print is closest to `embedding`, if at least
/// `voiceprint::VOICE_MATCH_THRESHOLD` close. A different embedding model never matches.
pub fn best_match<'a>(embedding: &[f32], model: &str, enrolled: &'a [Speaker]) -> Option<(&'a Speaker, f32)> {
    closest(embedding, model, enrolled).filter(|(_, score)| *score >= voiceprint::VOICE_MATCH_THRESHOLD)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// Lines that got a speaker now.
    pub assigned: u64,
    /// Voices recognised as someone already known.
    pub matched: usize,
    /// New unnamed speakers.
    pub created: usize,
}

/// Gives the meeting's speakerless lines their speakers and marks diarization completed. `remember`
/// is the "Remember voices" switch. Safe to call again with the same result.
pub async fn apply(
    pool: &SqlitePool,
    remember: bool,
    meeting_id: &str,
    lines: &[SpeakerLine],
    speakers: &[CloudSpeaker],
) -> Result<Applied, String> {
    let mut report = Applied::default();
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, audio_start_time, audio_end_time FROM transcripts
          WHERE meeting_id = ? AND speaker_id IS NULL ORDER BY audio_start_time ASC",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("Failed to read the transcript: {e}"))?;
    let by_label = assign_rows(&rows, lines);

    if !by_label.is_empty() {
        let enrolled = if remember {
            SpeakersRepository::get_enrolled_speakers(pool).await.map_err(|e| format!("Failed to load the known voices: {e}"))?
        } else {
            Vec::new()
        };
        let embeddings: HashMap<&str, &CloudSpeaker> = speakers.iter().map(|s| (s.id.as_str(), s)).collect();

        // Labels in the order they first speak.
        let used: HashSet<String> = by_label.iter().map(|(_, l)| l.clone()).collect();
        let mut order: Vec<String> = Vec::new();
        for line in lines {
            if let Some(l) = line.speaker.as_deref() {
                if used.contains(l) && !order.iter().any(|o| o == l) {
                    order.push(l.to_string());
                }
            }
        }
        for l in &used {
            if !order.contains(l) {
                order.push(l.clone());
            }
        }

        // Numbers for the diagnostics log (see `engines::speaker_numbers`): what the service sent and how close each voice came to
        // a saved print. Written before naming, so a reviewer sees why a voice was or was not recognised.
        {
            let mut seconds: HashMap<&str, f32> = HashMap::new();
            for line in lines {
                if let Some(l) = line.speaker.as_deref().filter(|l| used.contains(*l)) {
                    *seconds.entry(l).or_default() += (line.end - line.start).max(0.0) as f32;
                }
            }
            let seconds: Vec<(String, f32)> = order.iter().map(|l| (l.clone(), seconds.get(l.as_str()).copied().unwrap_or(0.0))).collect();
            let prints: Vec<(String, &[f32])> = order
                .iter()
                .filter_map(|l| embeddings.get(l.as_str()).filter(|s| !s.embedding.is_empty()).map(|s| (l.clone(), s.embedding.as_slice())))
                .collect();
            let stats = VoiceStats::from_parts(seconds, prints);
            let best: Vec<(String, f32)> = order
                .iter()
                .filter_map(|l| {
                    let cs = embeddings.get(l.as_str())?;
                    closest(&cs.embedding, &cs.embedding_model, &enrolled).map(|(_, score)| (l.clone(), score))
                })
                .collect();
            let compared = enrolled.iter().filter(|s| s.voiceprint.is_some()).count();
            note_cloud_run(super::jobs::expected_speaker_count(pool, meeting_id).await, &stats, &best, compared);
        }

        let matches: HashMap<String, (&Speaker, f32)> = order
            .iter()
            .filter_map(|label| {
                let cs = embeddings.get(label.as_str())?;
                best_match(&cs.embedding, &cs.embedding_model, &enrolled).map(|m| (label.clone(), m))
            })
            .collect();
        let mut used_names: HashSet<String> = matches.values().map(|(s, _)| s.display_name.clone()).collect();
        for s in SpeakersRepository::get_speakers_for_meeting(pool, meeting_id).await.unwrap_or_default() {
            used_names.insert(s.display_name);
        }

        let mut ids: HashMap<String, String> = HashMap::new();
        let mut next = 1usize;
        for label in &order {
            let embedding = embeddings.get(label.as_str()).filter(|s| !s.embedding.is_empty());
            if let Some((matched, score)) = matches.get(label) {
                log::info!("Cloud voice {} in meeting {} matched {} ({:.3})", label, meeting_id, matched.display_name, score);
                if let Some(cs) = embedding {
                    sample(pool, meeting_id, &matched.id, &cs.embedding, true).await;
                }
                report.matched += 1;
                ids.insert(label.clone(), matched.id.clone());
                continue;
            }
            let mut name = format!("Speaker {next}");
            while used_names.contains(&name) {
                next += 1;
                name = format!("Speaker {next}");
            }
            next += 1;
            used_names.insert(name.clone());
            let id = format!("speaker-{}", Uuid::new_v4());
            SpeakersRepository::create_speaker(pool, &id, &name).await.map_err(|e| format!("Failed to create a speaker: {e}"))?;
            if remember {
                if let Some(cs) = embedding {
                    sample(pool, meeting_id, &id, &cs.embedding, false).await;
                }
            }
            report.created += 1;
            ids.insert(label.clone(), id);
        }

        let assignments: Vec<(String, String)> =
            by_label.into_iter().filter_map(|(row, label)| ids.get(label.as_str()).map(|id| (row, id.clone()))).collect();
        report.assigned = SpeakersRepository::assign_transcript_speakers(pool, meeting_id, &assignments)
            .await
            .map_err(|e| format!("Failed to assign the speakers: {e}"))?;
        // Voice data stays with voices someone named.
        if let Err(e) = SpeakerEmbeddingsRepository::purge_unnamed(pool, chrono::Duration::days(UNNAMED_SAMPLE_DAYS)).await {
            log::warn!("Failed to purge the voice data of unnamed speakers: {e}");
        }
    }

    // Not "pending" forever, and not "completed" when nobody was told apart (the service skips a recording it cannot take,
    // or could not tell the voices): "unavailable" is what the desktop acts on, and the finished state is only for meetings
    // that have speakers.
    let status = if super::jobs::meeting_has_speakers(pool, meeting_id).await { "completed" } else { "unavailable" };
    sqlx::query("UPDATE meetings SET diarization_status = ? WHERE id = ? AND COALESCE(diarization_status, '') != ?")
        .bind(status)
        .bind(meeting_id)
        .bind(status)
        .execute(pool)
        .await
        .map_err(|e| format!("Failed to mark the speakers done: {e}"))?;
    Ok(report)
}

async fn sample(pool: &SqlitePool, meeting_id: &str, speaker_id: &str, embedding: &[f32], activate: bool) {
    let blob = voiceprint::embedding_to_blob(embedding);
    let id = format!("embedding-{}", Uuid::new_v4());
    if let Err(e) = SpeakerEmbeddingsRepository::upsert_sample(pool, &id, speaker_id, meeting_id, &blob, voiceprint::EMBEDDING_MODEL_NAME).await {
        log::warn!("Failed to store a voice sample for {speaker_id}: {e}");
        return;
    }
    if activate {
        if let Err(e) = SpeakersRepository::recompute_centroid(pool, speaker_id).await {
            log::warn!("Failed to refresh the voice print of {speaker_id}: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    fn cs(id: &str, embedding: Vec<f32>) -> CloudSpeaker {
        CloudSpeaker { id: id.into(), seconds: 30.0, embedding, embedding_model: voiceprint::EMBEDDING_MODEL_NAME.into() }
    }

    fn line(start: f64, end: f64, who: Option<&str>) -> SpeakerLine {
        SpeakerLine { start, end, speaker: who.map(str::to_string) }
    }

    async fn meeting_with_lines(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'M', '2026-10-01T00:00:00Z', '2026-10-01T00:00:00Z')")
            .execute(pool)
            .await
            .unwrap();
        for (i, (s, e)) in [(0.0, 4.0), (5.0, 9.0), (10.0, 14.0)].iter().enumerate() {
            sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration) VALUES (?, 'm1', 'x', 't', ?, ?, ?)")
                .bind(format!("t{i}"))
                .bind(s)
                .bind(e)
                .bind(e - s)
                .execute(pool)
                .await
                .unwrap();
        }
    }

    fn three_lines() -> Vec<SpeakerLine> {
        vec![line(0.0, 4.0, Some("S1")), line(5.0, 9.0, Some("S2")), line(10.0, 14.0, Some("S1"))]
    }

    async fn named_voice(pool: &SqlitePool, name: &str, embedding: &[f32]) -> String {
        let id = format!("speaker-{name}");
        SpeakersRepository::create_speaker(pool, &id, name).await.unwrap();
        SpeakersRepository::update_voiceprint(pool, &id, &voiceprint::embedding_to_blob(embedding), voiceprint::EMBEDDING_MODEL_NAME)
            .await
            .unwrap();
        id
    }

    async fn speaker_of(pool: &SqlitePool, t: &str) -> Option<String> {
        sqlx::query_scalar("SELECT speaker_id FROM transcripts WHERE id = ?").bind(t).fetch_one(pool).await.unwrap()
    }

    #[test]
    fn rows_take_the_label_of_the_line_they_overlap_most() {
        let lines = vec![line(0.0, 5.0, Some("S1")), line(5.0, 10.0, Some("S2"))];
        let rows: Vec<Row> = vec![("a".into(), Some(3.0), Some(8.0)), ("b".into(), Some(6.0), Some(9.0)), ("c".into(), None, None)];
        let got = assign_rows(&rows, &lines);
        assert_eq!(got, vec![("a".to_string(), "S2".to_string()), ("b".to_string(), "S2".to_string())]);
    }

    #[test]
    fn a_row_in_a_gap_takes_the_nearest_line_only_when_it_is_close() {
        let lines = vec![line(0.0, 2.0, Some("S1")), line(20.0, 22.0, Some("S2"))];
        let rows: Vec<Row> = vec![("near".into(), Some(2.5), Some(3.5)), ("far".into(), Some(10.0), Some(11.0))];
        assert_eq!(assign_rows(&rows, &lines), vec![("near".to_string(), "S1".to_string())]);
    }

    #[test]
    fn null_labels_assign_nothing() {
        let lines = vec![line(0.0, 5.0, None)];
        assert!(assign_rows(&[("a".into(), Some(0.0), Some(4.0))], &lines).is_empty());
    }

    #[tokio::test]
    async fn a_voice_that_matches_a_named_print_gets_that_person_and_a_stranger_gets_a_new_speaker() {
        let pool = test_pool().await;
        meeting_with_lines(&pool).await;
        let anna = named_voice(&pool, "Anna", &[1.0, 0.0, 0.0]).await;
        // S1 is Anna (cosine ~0.99); S2 points the other way (cosine 0): a non-match.
        let speakers = vec![cs("S1", vec![0.99, 0.1, 0.0]), cs("S2", vec![0.0, 1.0, 0.0])];
        let report = apply(&pool, true, "m1", &three_lines(), &speakers).await.unwrap();
        assert_eq!(report, Applied { assigned: 3, matched: 1, created: 1 });
        assert_eq!(speaker_of(&pool, "t0").await.as_deref(), Some(anna.as_str()));
        assert_eq!(speaker_of(&pool, "t2").await.as_deref(), Some(anna.as_str()));
        let other = speaker_of(&pool, "t1").await.unwrap();
        assert_ne!(other, anna);
        let (name,): (String,) = sqlx::query_as("SELECT display_name FROM speakers WHERE id = ?").bind(&other).fetch_one(&pool).await.unwrap();
        assert_eq!(name, "Speaker 1");
        let (status,): (String,) = sqlx::query_as("SELECT diarization_status FROM meetings WHERE id = 'm1'").fetch_one(&pool).await.unwrap();
        assert_eq!(status, "completed");
        // The stranger's sample is kept but not activated: no voice print until someone names it.
        let (samples,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speaker_embeddings WHERE speaker_id = ?").bind(&other).fetch_one(&pool).await.unwrap();
        assert_eq!(samples, 1);
        let enrolled = SpeakersRepository::get_enrolled_speakers(&pool).await.unwrap();
        assert!(enrolled.iter().all(|s| s.id != other), "an unnamed voice is never matched later");
    }

    #[tokio::test]
    async fn with_remember_voices_off_nothing_is_matched_or_stored() {
        let pool = test_pool().await;
        meeting_with_lines(&pool).await;
        let anna = named_voice(&pool, "Anna", &[1.0, 0.0, 0.0]).await;
        let speakers = vec![cs("S1", vec![1.0, 0.0, 0.0]), cs("S2", vec![0.0, 1.0, 0.0])];
        let report = apply(&pool, false, "m1", &three_lines(), &speakers).await.unwrap();
        assert_eq!(report, Applied { assigned: 3, matched: 0, created: 2 });
        assert_ne!(speaker_of(&pool, "t0").await.as_deref(), Some(anna.as_str()), "the print was not used");
        let (samples,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speaker_embeddings").fetch_one(&pool).await.unwrap();
        assert_eq!(samples, 0, "no voice data is stored");
    }

    #[tokio::test]
    async fn a_repeated_job_neither_duplicates_speakers_nor_touches_assigned_lines() {
        let pool = test_pool().await;
        meeting_with_lines(&pool).await;
        let speakers = vec![cs("S1", vec![1.0, 0.0, 0.0]), cs("S2", vec![0.0, 1.0, 0.0])];
        apply(&pool, true, "m1", &three_lines(), &speakers).await.unwrap();
        let (before,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speakers WHERE id != 'speaker-me'").fetch_one(&pool).await.unwrap();
        // A person renamed S2's speaker and corrected line t1 to S1's voice in between.
        let s1 = speaker_of(&pool, "t0").await.unwrap();
        sqlx::query("UPDATE transcripts SET speaker_id = ? WHERE id = 't1'").bind(&s1).execute(&pool).await.unwrap();
        let again = apply(&pool, true, "m1", &three_lines(), &speakers).await.unwrap();
        assert_eq!(again, Applied::default());
        let (after,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speakers WHERE id != 'speaker-me'").fetch_one(&pool).await.unwrap();
        assert_eq!(before, after);
        assert_eq!(speaker_of(&pool, "t1").await.as_deref(), Some(s1.as_str()), "the correction stays");
    }

    #[tokio::test]
    async fn no_speakers_or_null_labels_leave_the_lines_without_speakers_and_the_meeting_unavailable() {
        let pool = test_pool().await;
        meeting_with_lines(&pool).await;
        let unlabelled = vec![line(0.0, 4.0, None), line(5.0, 9.0, None)];
        let report = apply(&pool, true, "m1", &unlabelled, &[]).await.unwrap();
        assert_eq!(report, Applied::default());
        assert_eq!(speaker_of(&pool, "t0").await, None);
        let (status,): (String,) = sqlx::query_as("SELECT diarization_status FROM meetings WHERE id = 'm1'").fetch_one(&pool).await.unwrap();
        assert_eq!(status, "unavailable", "a meeting nobody was told apart in is not completed");
    }

    #[test]
    fn a_print_made_with_another_model_never_matches() {
        let anna = Speaker {
            id: "a".into(),
            display_name: "Anna".into(),
            voiceprint: Some(voiceprint::embedding_to_blob(&[1.0, 0.0])),
            embedding_model: Some(voiceprint::EMBEDDING_MODEL_NAME.into()),
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        };
        assert!(best_match(&[1.0, 0.0], voiceprint::EMBEDDING_MODEL_NAME, std::slice::from_ref(&anna)).is_some());
        assert!(best_match(&[1.0, 0.0], "other_model", std::slice::from_ref(&anna)).is_none());
        assert!(best_match(&[], "", std::slice::from_ref(&anna)).is_none());
        let just_below = [0.7f32, 0.714]; // cosine ~0.70 < 0.75
        assert!(best_match(&just_below, "", std::slice::from_ref(&anna)).is_none());
    }

    #[test]
    fn the_closest_score_is_known_even_when_it_is_no_match() {
        let anna = Speaker {
            id: "a".into(),
            display_name: "Anna".into(),
            voiceprint: Some(voiceprint::embedding_to_blob(&[1.0, 0.0])),
            embedding_model: Some(voiceprint::EMBEDDING_MODEL_NAME.into()),
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        };
        let just_below = [0.7f32, 0.714];
        let (_, score) = closest(&just_below, "", std::slice::from_ref(&anna)).expect("a score below the threshold is still reported");
        assert!((0.6..voiceprint::VOICE_MATCH_THRESHOLD).contains(&score));
        assert!(best_match(&just_below, "", std::slice::from_ref(&anna)).is_none());
        assert!(closest(&[1.0, 0.0], "other_model", std::slice::from_ref(&anna)).is_none(), "another model is not compared at all");
    }
}
