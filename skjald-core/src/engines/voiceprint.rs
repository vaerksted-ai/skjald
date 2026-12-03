//! Voice prints: a speaker embedding kept for a person the user has named, so a later meeting
//! recognises the voice.
//!
//! The arithmetic (cosine similarity, averaging, the blob format in `speakers.voiceprint` and
//! `speaker_embeddings.embedding`) is always built; computing an embedding and enrolling a speaker
//! need the `diarization` feature (sherpa-onnx). Moved from the Tauri crate's
//! `audio/voiceprint.rs`, which re-exports it.

use anyhow::{anyhow, Result};

pub const VOICE_MATCH_THRESHOLD: f32 = 0.75;
pub const MIN_ENROLLMENT_SECONDS: f32 = 1.5;
pub const EMBEDDING_MODEL_NAME: &str = "nemo_en_titanet_small";

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }
    dot / (norm_a * norm_b)
}

pub fn embedding_to_blob(embedding: &[f32]) -> Vec<u8> {
    bytemuck::cast_slice(embedding).to_vec()
}

/// `bytemuck::pod_collect_to_vec` copies into an aligned buffer, so this is
/// safe even for a sqlx-returned `Vec<u8>` that isn't `f32`-aligned.
pub fn blob_to_embedding(blob: &[u8]) -> Result<Vec<f32>> {
    if blob.len() % std::mem::size_of::<f32>() != 0 {
        return Err(anyhow!("Voiceprint blob length {} is not a multiple of f32 size", blob.len()));
    }
    Ok(bytemuck::pod_collect_to_vec(blob))
}

pub fn average_embeddings(samples: &[Vec<f32>]) -> Vec<f32> {
    let Some(first) = samples.first() else {
        return Vec::new();
    };
    let mut sum = vec![0f32; first.len()];
    for sample in samples {
        for (acc, v) in sum.iter_mut().zip(sample.iter()) {
            *acc += v;
        }
    }
    let count = samples.len() as f32;
    for v in sum.iter_mut() {
        *v /= count;
    }
    sum
}

/// Below this a voice is not offered as a suggestion at all.
pub const SUGGEST_MIN: f32 = 0.55;
/// The best candidate must beat the next one by this much, or the voice is ambiguous and nobody is suggested.
pub const SUGGEST_MARGIN: f32 = 0.03;

/// A voice in a meeting that sounds like a person already saved, but not enough to be named without asking
/// (the same person scores 0.6 to 0.7 between a phone and a later phone recording; naming needs
/// `VOICE_MATCH_THRESHOLD`). The person decides: yes names the voice (and teaches the print), no does nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceSuggestion {
    pub speaker_id: String,
    pub known_speaker_id: String,
    pub name: String,
    pub score: f32,
}

/// The saved person a stored sample sounds most like, if one clearly does: at least `SUGGEST_MIN`, and ahead of the
/// next by `SUGGEST_MARGIN`. `known` is (id, name, voice print).
pub fn best_suggestion(sample: &[f32], known: &[(String, String, Vec<f32>)]) -> Option<(String, String, f32)> {
    let mut scored: Vec<(&(String, String, Vec<f32>), f32)> =
        known.iter().map(|k| (k, cosine_similarity(sample, &k.2))).collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let (best, score) = scored.first()?;
    if *score < SUGGEST_MIN {
        return None;
    }
    if let Some((_, second)) = scored.get(1) {
        if score - second < SUGGEST_MARGIN {
            return None;
        }
    }
    Some((best.0.clone(), best.1.clone(), *score))
}

/// For each voice in the meeting still called "Speaker N" that kept a sample, the saved person it sounds like.
pub async fn suggest_voices(pool: &sqlx::SqlitePool, meeting_id: &str) -> Result<Vec<VoiceSuggestion>> {
    use crate::database::repositories::speaker::SpeakersRepository;
    let samples: Vec<(String, Vec<u8>)> = sqlx::query_as(
        "SELECT s.id, e.embedding FROM speakers s JOIN speaker_embeddings e ON e.speaker_id = s.id AND e.meeting_id = ?
          WHERE s.display_name GLOB 'Speaker [0-9]*' AND s.display_name NOT GLOB 'Speaker [0-9]*[^0-9]*' AND s.id != 'speaker-me'",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await
    .map_err(|e| anyhow!("Failed to read the voices of this meeting: {e}"))?;
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    let enrolled = SpeakersRepository::get_enrolled_speakers(pool)
        .await
        .map_err(|e| anyhow!("Failed to read the saved voices: {e}"))?;
    let known: Vec<(String, String, Vec<f32>)> = enrolled
        .into_iter()
        .filter(|s| s.id != "speaker-me")
        .filter(|s| !(s.display_name.starts_with("Speaker ") && s.display_name[8..].chars().all(|c| c.is_ascii_digit())))
        .filter_map(|s| {
            let print = blob_to_embedding(s.voiceprint.as_deref()?).ok()?;
            Some((s.id, s.display_name, print))
        })
        .collect();
    let mut out = Vec::new();
    for (speaker_id, blob) in samples {
        let Ok(sample) = blob_to_embedding(&blob) else { continue };
        if let Some((known_id, name, score)) = best_suggestion(&sample, &known) {
            out.push(VoiceSuggestion { speaker_id, known_speaker_id: known_id, name, score });
        }
    }
    crate::diag::note("voices", &format!("{} voice(s) of a meeting sound like a saved person", out.len()));
    Ok(out)
}

/// Naming a voice that diarization already stored a sample for (it keeps one per new voice, without
/// a voice print, because the audio is deleted before anyone names anyone): average it into the
/// voice's voice print now, so later meetings can recognise it. False when there is no stored sample
/// for this voice in this meeting.
pub async fn activate_stored_sample(pool: &sqlx::SqlitePool, speaker_id: &str, meeting_id: &str) -> Result<bool> {
    use crate::database::repositories::speaker::SpeakersRepository;
    use crate::database::repositories::speaker_embeddings::SpeakerEmbeddingsRepository;
    if !SpeakerEmbeddingsRepository::sample_exists(pool, speaker_id, meeting_id)
        .await
        .map_err(|e| anyhow!("Failed to check existing embedding sample: {}", e))?
    {
        return Ok(false);
    }
    SpeakersRepository::recompute_centroid(pool, speaker_id)
        .await
        .map_err(|e| anyhow!("Failed to activate the voice print: {}", e))?;
    Ok(true)
}


/// Shortest take that makes a voice print of the owner's voice (16 kHz mono samples).
/// How many recordings of their own voice the person can keep (the newest), so a second language adds to the first.
pub const OWN_VOICE_TAKES: i64 = 3;

pub const MIN_OWN_VOICE_SECONDS: f32 = 8.0;
/// A take quieter than this (RMS) is the room, not a voice.
const OWN_VOICE_MIN_RMS: f32 = 0.004;

/// Whether a recording of the owner reading a prompt is usable: long enough and not silence. The text is
/// what the person is told.
pub fn check_own_voice_take(samples_16k: &[f32]) -> Result<(), String> {
    let seconds = samples_16k.len() as f32 / 16_000.0;
    if seconds < MIN_OWN_VOICE_SECONDS {
        return Err(format!("That was too short ({seconds:.0} seconds). Please keep talking for about {} seconds.", MIN_OWN_VOICE_SECONDS as u32));
    }
    let rms = (samples_16k.iter().map(|s| s * s).sum::<f32>() / samples_16k.len() as f32).sqrt();
    if rms < OWN_VOICE_MIN_RMS {
        return Err("Skjald could not hear you. Check that the right microphone is selected and try again.".to_string());
    }
    Ok(())
}

/// Whether the owner has taught Skjald their voice (a stored print on the fixed "Me" speaker).
pub async fn own_voice_known(pool: &sqlx::SqlitePool) -> Result<bool> {
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speakers WHERE id = 'speaker-me' AND voiceprint IS NOT NULL")
        .fetch_one(pool)
        .await
        .map_err(|e| anyhow!("Failed to read the saved voice: {e}"))?;
    Ok(n > 0)
}

/// Removes the owner's own voice print and every sample behind it (including those learned from meetings).
pub async fn forget_own_voice(pool: &sqlx::SqlitePool) -> Result<()> {
    let mut tx = pool.begin().await.map_err(|e| anyhow!("{e}"))?;
    sqlx::query("DELETE FROM speaker_embeddings WHERE speaker_id = 'speaker-me'").execute(&mut *tx).await.map_err(|e| anyhow!("{e}"))?;
    sqlx::query("UPDATE speakers SET voiceprint = NULL, embedding_model = NULL WHERE id = 'speaker-me'")
        .execute(&mut *tx)
        .await
        .map_err(|e| anyhow!("{e}"))?;
    tx.commit().await.map_err(|e| anyhow!("{e}"))?;
    Ok(())
}

#[cfg(feature = "diarization")]
pub use extractor::*;

#[cfg(feature = "diarization")]
mod extractor {
    use super::*;
    use crate::database::models::Transcript;
    use crate::database::repositories::meeting::MeetingsRepository;
    use crate::database::repositories::speaker::{SpeakersRepository, ME_SPEAKER_ID};
    use crate::database::repositories::speaker_embeddings::SpeakerEmbeddingsRepository;
    use crate::engines::audio16k;
    use crate::engines::diarization::ensure_diarization_models;
    use crate::host::Host;
    use log::info;
    use sherpa_onnx::{SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig};
    use sqlx::SqlitePool;
    use std::path::PathBuf;
    use uuid::Uuid;

    pub fn compute_embedding(extractor: &SpeakerEmbeddingExtractor, sample_rate: i32, audio: &[f32]) -> Option<Vec<f32>> {
        let stream = extractor.create_stream()?;
        stream.accept_waveform(sample_rate, audio);
        stream.input_finished();
        if !extractor.is_ready(&stream) {
            return None;
        }
        extractor.compute(&stream)
    }

    /// Longest single audio span fed to the TitaNet embedding extractor per inference
    /// call. sherpa-onnx's exported TitaNet graph has an internal masked-conv `Where`
    /// node whose mask-length and activation-length calculations diverge on long
    /// utterances -- observed in production as an onnxruntime broadcast error
    /// (`12288 by 16745`, ~2-3 minutes of concatenated speech) that surfaces as an
    /// uncatchable foreign exception across the Rust/C++ FFI boundary and aborts the
    /// whole process. 30s is comfortably clear of that threshold.
    const MAX_EMBEDDING_CHUNK_SECONDS: f32 = 30.0;

    /// Same as `compute_embedding`, but splits `audio` into `MAX_EMBEDDING_CHUNK_SECONDS`-sized
    /// chunks and averages the per-chunk embeddings when it's longer than that. A speaker's total
    /// speech in a meeting is unbounded, so call sites use this rather than `compute_embedding`.
    pub fn compute_embedding_chunked(extractor: &SpeakerEmbeddingExtractor, sample_rate: i32, audio: &[f32]) -> Option<Vec<f32>> {
        let chunk_len = (MAX_EMBEDDING_CHUNK_SECONDS * sample_rate as f32) as usize;
        if chunk_len == 0 || audio.len() <= chunk_len {
            return compute_embedding(extractor, sample_rate, audio);
        }
        let chunk_embeddings: Vec<Vec<f32>> =
            audio.chunks(chunk_len).filter_map(|chunk| compute_embedding(extractor, sample_rate, chunk)).collect();
        if chunk_embeddings.is_empty() {
            return None;
        }
        Some(average_embeddings(&chunk_embeddings))
    }

    /// Enrols a voice that was just named everywhere (`sessions::name_voice` has no session to
    /// point at): a sample from each of the three most recent sessions it speaks in that has none
    /// yet. Returns how many sessions were looked at.
    pub async fn enroll_voice_everywhere(host: &dyn Host, pool: &SqlitePool, speaker_id: &str) -> Result<usize> {
        let meetings: Vec<(String,)> = sqlx::query_as(
            "SELECT t.meeting_id FROM transcripts t JOIN meetings m ON m.id = t.meeting_id
              WHERE t.speaker_id = ? GROUP BY t.meeting_id ORDER BY m.created_at DESC LIMIT 3",
        )
        .bind(speaker_id)
        .fetch_all(pool)
        .await
        .map_err(|e| anyhow!("Failed to find the sessions of this voice: {}", e))?;
        for (meeting_id,) in &meetings {
            if let Err(e) = enroll_speaker(host, pool, meeting_id, speaker_id).await {
                log::warn!("Voice enrolment for {speaker_id} in {meeting_id} failed: {e}");
            }
        }
        Ok(meetings.len())
    }

    /// Computes and persists a voiceprint sample for `speaker_id` from this meeting's speech, then
    /// recomputes that speaker's cached centroid. Skips silently (not an error) when there isn't
    /// enough speech for a reliable embedding, for the fixed "Me" speaker, and when "Remember
    /// voices" is off.
    pub async fn enroll_speaker(host: &dyn Host, pool: &SqlitePool, meeting_id: &str, speaker_id: &str) -> Result<()> {
        if speaker_id == ME_SPEAKER_ID {
            info!("Skipping voice enrollment for the fixed \"Me\" speaker");
            return Ok(());
        }
        if !crate::settings::store::remember_voices(&host.app_data_dir()) {
            info!("Voice prints are switched off; not enrolling speaker {}", speaker_id);
            return Ok(());
        }

        // Online-meeting diarization already stored a sample for every system-channel cluster from
        // clean audio that is long deleted by now: naming the voice activates it.
        if activate_stored_sample(pool, speaker_id, meeting_id).await? {
            info!("Speaker {} already has an embedding sample for meeting {}; activated it", speaker_id, meeting_id);
            return Ok(());
        }

        let meeting = MeetingsRepository::get_meeting_metadata(pool, meeting_id)
            .await
            .map_err(|e| anyhow!("Failed to load meeting: {}", e))?
            .ok_or_else(|| anyhow!("Meeting not found: {}", meeting_id))?;
        let folder_path = meeting.folder_path.ok_or_else(|| anyhow!("Meeting {} has no folder_path", meeting_id))?;
        let audio_path = crate::audio_files::find_audio_file(&PathBuf::from(folder_path))?;

        let transcripts: Vec<Transcript> = sqlx::query_as::<_, Transcript>(
            "SELECT * FROM transcripts WHERE meeting_id = ? AND speaker_id = ? ORDER BY audio_start_time ASC",
        )
        .bind(meeting_id)
        .bind(speaker_id)
        .fetch_all(pool)
        .await
        .map_err(|e| anyhow!("Failed to fetch transcripts: {}", e))?;

        let windows: Vec<(f64, f64)> = transcripts
            .into_iter()
            .filter_map(|t| match (t.audio_start_time, t.audio_end_time) {
                (Some(start), Some(end)) if end > start => Some((start, end)),
                _ => None,
            })
            .collect();
        let total_seconds: f64 = windows.iter().map(|(start, end)| end - start).sum();
        if total_seconds < MIN_ENROLLMENT_SECONDS as f64 {
            info!(
                "Skipping voice enrollment for speaker {} in meeting {}: only {:.2}s of speech (need {:.2}s)",
                speaker_id, meeting_id, total_seconds, MIN_ENROLLMENT_SECONDS
            );
            return Ok(());
        }

        let samples = tokio::task::spawn_blocking(move || audio16k::decode_16k_mono(&audio_path))
            .await
            .map_err(|e| anyhow!("Decode task panicked: {}", e))??;
        let mut speech: Vec<f32> = Vec::new();
        for (start, end) in &windows {
            let start_idx = ((*start * 16000.0) as usize).min(samples.len());
            let end_idx = ((*end * 16000.0) as usize).min(samples.len());
            if end_idx > start_idx {
                speech.extend_from_slice(&samples[start_idx..end_idx]);
            }
        }

        let (_, embed_model_path) = ensure_diarization_models(host, meeting_id).await?;
        let embed_model_path_str = embed_model_path.to_string_lossy().into_owned();
        let embedding = tokio::task::spawn_blocking(move || -> Result<Vec<f32>> {
            let config = SpeakerEmbeddingExtractorConfig { model: Some(embed_model_path_str), ..Default::default() };
            let extractor = SpeakerEmbeddingExtractor::create(&config)
                .ok_or_else(|| anyhow!("Failed to initialize speaker embedding extractor"))?;
            compute_embedding_chunked(&extractor, 16000, &speech).ok_or_else(|| anyhow!("Failed to compute voice embedding"))
        })
        .await
        .map_err(|e| anyhow!("Embedding task panicked: {}", e))??;

        let blob = embedding_to_blob(&embedding);
        let sample_id = format!("embedding-{}", Uuid::new_v4());
        SpeakerEmbeddingsRepository::upsert_sample(pool, &sample_id, speaker_id, meeting_id, &blob, EMBEDDING_MODEL_NAME)
            .await
            .map_err(|e| anyhow!("Failed to save voice embedding sample: {}", e))?;
        SpeakersRepository::recompute_centroid(pool, speaker_id)
            .await
            .map_err(|e| anyhow!("Failed to recompute voiceprint centroid: {}", e))?;

        info!(
            "Enrolled voiceprint sample for speaker {} from meeting {} ({:.2}s of speech)",
            speaker_id, meeting_id, total_seconds
        );
        Ok(())
    }

    /// Teaches Skjald the owner's own voice from a take of them speaking (16 kHz mono). It becomes the
    /// "Me" speaker's print, so a voice that matches it is labelled "Me" in meetings where the microphone
    /// hears everyone (a room, a phone, Cloud). It replaces an earlier take; what later meetings added stays.
    pub async fn enroll_own_voice(host: &dyn Host, pool: &SqlitePool, samples_16k: Vec<f32>) -> Result<()> {
        if !crate::settings::store::remember_voices(&host.app_data_dir()) {
            return Err(anyhow!("Voice prints are switched off in Settings > Privacy. Turn on Remember voices first."));
        }
        check_own_voice_take(&samples_16k).map_err(|e| anyhow!(e))?;

        let (_, embed_model_path) = ensure_diarization_models(host, "own-voice").await?;
        let embed_model_path_str = embed_model_path.to_string_lossy().into_owned();
        let embedding = tokio::task::spawn_blocking(move || -> Result<Vec<f32>> {
            let config = SpeakerEmbeddingExtractorConfig { model: Some(embed_model_path_str), ..Default::default() };
            let extractor = SpeakerEmbeddingExtractor::create(&config)
                .ok_or_else(|| anyhow!("Failed to initialize speaker embedding extractor"))?;
            compute_embedding_chunked(&extractor, 16000, &samples_16k).ok_or_else(|| anyhow!("Failed to compute voice embedding"))
        })
        .await
        .map_err(|e| anyhow!("Embedding task panicked: {}", e))??;

        // The take has no meeting: a NULL meeting_id keeps it (the unique index lets NULLs repeat). A new take is
        // added to the earlier ones (one in each language the person speaks), the newest `OWN_VOICE_TAKES` kept.
        sqlx::query(
            "DELETE FROM speaker_embeddings WHERE speaker_id = ? AND meeting_id IS NULL AND id NOT IN (
                SELECT id FROM speaker_embeddings WHERE speaker_id = ? AND meeting_id IS NULL ORDER BY created_at DESC LIMIT ?)",
        )
        .bind(ME_SPEAKER_ID)
        .bind(ME_SPEAKER_ID)
        .bind(OWN_VOICE_TAKES - 1)
        .execute(pool)
        .await
        .map_err(|e| anyhow!("Failed to trim the earlier voice takes: {e}"))?;
        let blob = embedding_to_blob(&embedding);
        sqlx::query(
            "INSERT INTO speaker_embeddings (id, speaker_id, meeting_id, embedding, embedding_model, created_at) VALUES (?, ?, NULL, ?, ?, ?)",
        )
        .bind(format!("embedding-{}", Uuid::new_v4()))
        .bind(ME_SPEAKER_ID)
        .bind(&blob)
        .bind(EMBEDDING_MODEL_NAME)
        .bind(chrono::Utc::now())
        .execute(pool)
        .await
        .map_err(|e| anyhow!("Failed to save your voice: {e}"))?;
        SpeakersRepository::recompute_centroid(pool, ME_SPEAKER_ID)
            .await
            .map_err(|e| anyhow!("Failed to save your voice print: {e}"))?;
        info!("Enrolled the owner's own voice print");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cosine_similarity_identical_vectors() {
        let a = vec![1.0, 2.0, 3.0];
        assert!((cosine_similarity(&a, &a) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_cosine_similarity_orthogonal_vectors() {
        let a = vec![1.0, 0.0];
        let b = vec![0.0, 1.0];
        assert!(cosine_similarity(&a, &b).abs() < 1e-6);
    }

    #[test]
    fn test_cosine_similarity_mismatched_lengths() {
        let a = vec![1.0, 2.0];
        let b = vec![1.0, 2.0, 3.0];
        assert_eq!(cosine_similarity(&a, &b), 0.0);
    }

    #[test]
    fn test_cosine_similarity_zero_vector() {
        let a = vec![0.0, 0.0];
        let b = vec![1.0, 2.0];
        assert_eq!(cosine_similarity(&a, &b), 0.0);
    }

    #[test]
    fn test_embedding_blob_round_trip() {
        let embedding = vec![0.1f32, -0.5, 3.25, 100.0];
        let blob = embedding_to_blob(&embedding);
        let round_tripped = blob_to_embedding(&blob).unwrap();
        assert_eq!(embedding, round_tripped);
    }

    #[test]
    fn test_blob_to_embedding_rejects_misaligned_length() {
        let blob = vec![0u8, 1, 2];
        assert!(blob_to_embedding(&blob).is_err());
    }

    #[test]
    fn test_average_embeddings() {
        let samples = vec![vec![1.0, 1.0], vec![3.0, 5.0]];
        assert_eq!(average_embeddings(&samples), vec![2.0, 3.0]);
    }

    #[test]
    fn test_average_embeddings_empty() {
        let samples: Vec<Vec<f32>> = Vec::new();
        assert_eq!(average_embeddings(&samples), Vec::<f32>::new());
    }
}

#[cfg(test)]
mod suggestion_tests {
    use super::*;

    fn known(id: &str, name: &str, print: Vec<f32>) -> (String, String, Vec<f32>) {
        (id.to_string(), name.to_string(), print)
    }

    #[test]
    fn a_clear_second_tier_match_is_suggested() {
        // cosine of (1,0) and (0.65, 0.76) is 0.65: under the 0.75 that names a voice, over the 0.55 that suggests one.
        let sample = vec![1.0, 0.0];
        let people = vec![known("a", "Mette", vec![0.65, 0.76]), known("b", "Jens", vec![0.0, 1.0])];
        let (id, name, score) = best_suggestion(&sample, &people).unwrap();
        assert_eq!((id.as_str(), name.as_str()), ("a", "Mette"));
        assert!((0.55..0.75).contains(&score), "{score}");
    }

    #[test]
    fn nothing_close_suggests_nobody() {
        assert!(best_suggestion(&[1.0, 0.0], &[known("b", "Jens", vec![0.0, 1.0])]).is_none());
        assert!(best_suggestion(&[1.0, 0.0], &[]).is_none());
    }

    #[test]
    fn two_equally_close_people_suggest_nobody() {
        let sample = vec![1.0, 0.0];
        let people = vec![known("a", "Mette", vec![0.65, 0.76]), known("b", "Anna", vec![0.64, -0.77])];
        assert!(best_suggestion(&sample, &people).is_none());
    }

    #[tokio::test]
    async fn an_unnamed_voice_with_a_stored_sample_is_matched_to_a_saved_person() {
        use crate::test_support::test_pool;
        let pool = test_pool().await;
        let now = chrono::Utc::now();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, started_at) VALUES ('m1','A',?,?,?)")
            .bind(now).bind(now).bind(now.to_rfc3339()).execute(&pool).await.unwrap();
        for (id, name, print) in [("k1", "Mette", Some(vec![0.65f32, 0.76])), ("sp1", "Speaker 1", None), ("sp2", "Anna", None)] {
            sqlx::query("INSERT INTO speakers (id, display_name, voiceprint, created_at, updated_at) VALUES (?,?,?,?,?)")
                .bind(id).bind(name).bind(print.map(|p| embedding_to_blob(&p))).bind(now).bind(now)
                .execute(&pool).await.unwrap();
        }
        for (i, speaker) in ["sp1", "sp2"].iter().enumerate() {
            sqlx::query("INSERT INTO speaker_embeddings (id, speaker_id, meeting_id, embedding, embedding_model, created_at) VALUES (?,?, 'm1', ?, 'm', ?)")
                .bind(format!("e{i}")).bind(speaker).bind(embedding_to_blob(&[1.0f32, 0.0])).bind(now)
                .execute(&pool).await.unwrap();
        }
        let found = suggest_voices(&pool, "m1").await.unwrap();
        // Only the unnamed voice is asked about, and it sounds like Mette; Anna is already named.
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].speaker_id.as_str(), found[0].known_speaker_id.as_str(), found[0].name.as_str()), ("sp1", "k1", "Mette"));
        assert!(suggest_voices(&pool, "none").await.unwrap().is_empty());
    }

    #[test]
    fn own_voice_take_must_be_long_enough_and_audible() {
        assert!(check_own_voice_take(&vec![0.1; 16_000 * 3]).unwrap_err().contains("too short"));
        assert!(check_own_voice_take(&vec![0.0; 16_000 * 10]).unwrap_err().contains("could not hear"));
        assert!(check_own_voice_take(&vec![0.1; 16_000 * 10]).is_ok());
    }
}
