//! Speaker diarization ("who spoke"): a batch job that clusters a session's audio into
//! "Speaker N" voices and attaches them to the transcript lines.
//!
//! Moved out of the Tauri crate's `audio/diarization.rs` (which re-exports the pure parts and keeps
//! its own online-meeting orchestration). It runs once per session after Stop or Import, not as a
//! persistent engine: a fresh sherpa-onnx diarizer is made, used and dropped per job.
//!
//! What is always built (and tested with no model): turning a clustering into speakers
//! ([`apply_clustering`]: matching enrolled voice prints, naming new voices, assigning lines, and
//! setting `meetings.diarization_status`), the merge of over-segmented clusters, and the
//! line-to-segment assignment. What needs the `diarization` feature: downloading the two models
//! and running the offline clustering ([`run_diarization`]).
//!
//! Events, with the Tauri app's names and payloads: `diarization-progress`
//! `{meeting_id, stage, progress_percentage, message}`, `diarization-complete`
//! `{meeting_id, speaker_count}`, `diarization-error` `{meeting_id, error}`.
//!
//! Not here: the online-meeting mode (separate mic and system tracks), which needs the desktop's
//! transient audio sink. A phone take is one mixed mic track, which is the legacy path.

use crate::database::models::{Speaker, Transcript};
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::speaker::SpeakersRepository;
use crate::database::repositories::speaker_embeddings::SpeakerEmbeddingsRepository;
use crate::engines::voiceprint;
use crate::host::Host;
use anyhow::{anyhow, Result};
use log::{error, info, warn};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use uuid::Uuid;

/// `(start seconds, end seconds, cluster id)`.
pub type Segment = (f32, f32, i32);

/// The two model addresses speaker separation downloads from (`crate::mirror::all_model_urls`).
pub fn model_urls() -> Vec<String> {
    vec![SEGMENTATION_ARCHIVE_URL.to_string(), EMBEDDING_MODEL_URL.to_string()]
}

/// Cosine-similarity threshold for merging two clusters produced by the *same*
/// diarization run into a single speaker. Deliberately looser than
/// `voiceprint::VOICE_MATCH_THRESHOLD` (which gates matching a voice *across*
/// different recordings): same-session clusters share mic/room/codec conditions,
/// so a conversational pause or brief noise burst can split one real speaker's
/// turns across two pyannote clusters whose embeddings score lower than a
/// same-person match normally would. Tuned against a real over-segmented
/// meeting where two clusters later confirmed to be the same speaker measured
/// ~0.71 cosine similarity -- just under the cross-meeting 0.75 threshold.
pub const INTRA_MEETING_MERGE_THRESHOLD: f32 = 0.6;

pub const SEGMENTATION_DIR_NAME: &str = "sherpa-onnx-pyannote-segmentation-3-0";
pub const SEGMENTATION_MODEL_FILE: &str = "model.onnx";
pub const EMBEDDING_MODEL_FILE: &str = "nemo_en_titanet_small.onnx";

const SEGMENTATION_ARCHIVE_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2";
const EMBEDDING_MODEL_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/nemo_en_titanet_small.onnx";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiarizationProgress {
    pub meeting_id: String,
    pub stage: String,
    pub progress_percentage: u32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiarizationComplete {
    pub meeting_id: String,
    pub speaker_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiarizationError {
    pub meeting_id: String,
    pub error: String,
}

fn emit_progress(host: &dyn Host, meeting_id: &str, stage: &str, progress: u32, message: &str) {
    host.emit(
        "diarization-progress",
        json!(DiarizationProgress {
            meeting_id: meeting_id.to_string(),
            stage: stage.to_string(),
            progress_percentage: progress,
            message: message.to_string(),
        }),
    );
}

// ---------------------------------------------------------------------------
// One at a time
// ---------------------------------------------------------------------------

/// Jobs running or waiting. Diarization is memory hungry (two ONNX models), so jobs run one after
/// another; a take saved while an import is being diarized simply waits its turn.
static JOBS: AtomicUsize = AtomicUsize::new(0);
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn is_diarization_in_progress() -> bool {
    JOBS.load(Ordering::SeqCst) > 0
}

struct JobCount;
impl JobCount {
    fn new() -> Self {
        JOBS.fetch_add(1, Ordering::SeqCst);
        JobCount
    }
}
impl Drop for JobCount {
    fn drop(&mut self) {
        JOBS.fetch_sub(1, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------
// Limits: how long a meeting diarization takes on, and when it waits
// ---------------------------------------------------------------------------

/// Threads each sherpa model may use. Bounded so the job cannot take every core of a phone.
pub const DIARIZATION_THREADS: i32 = 2;

/// How long a take may be and still be diarized, by the device's reported memory. The whole file is
/// decoded to one 16 kHz buffer (about 230 MB an hour) and the models need several times that again
/// (est., not measured on a phone). Unknown memory (a desktop) gets the largest cap.
pub fn max_diarization_secs(device_ram_mib: Option<u64>) -> f64 {
    match device_ram_mib {
        Some(m) if m < 5 * 1024 => 30.0 * 60.0,
        Some(m) if m < 7 * 1024 => 60.0 * 60.0,
        _ => 120.0 * 60.0,
    }
}

/// What to do with a job right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Run,
    /// The outcome model is generating: wait, never hold both in memory.
    WaitForWriteUp,
    /// Too long for this device: leave the speakers unnamed.
    TooLong,
}

pub fn gate(duration_secs: f64, device_ram_mib: Option<u64>, writing_up: bool) -> Gate {
    if duration_secs > max_diarization_secs(device_ram_mib) {
        Gate::TooLong
    } else if writing_up {
        Gate::WaitForWriteUp
    } else {
        Gate::Run
    }
}

static DEVICE_RAM_MIB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The host tells the core the device's reported memory (0 or never called: unknown).
pub fn set_device_ram_mib(mib: u64) {
    DEVICE_RAM_MIB.store(mib, Ordering::SeqCst);
}

fn device_ram_mib() -> Option<u64> {
    match DEVICE_RAM_MIB.load(Ordering::SeqCst) {
        0 => None,
        n => Some(n),
    }
}

/// How long a waiting job gives the write-up before it gives up (the speakers stay unnamed).
const WRITE_UP_WAIT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// Reconciles crash-stale `diarization_status = 'running'` rows (the app quit mid-job) to `failed`.
/// Call once at launch, before any job can start.
pub async fn reconcile_stale_diarization_on_startup(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    MeetingsRepository::sweep_stale_diarization_status(pool).await
}

// ---------------------------------------------------------------------------
// Pure rules
// ---------------------------------------------------------------------------

/// Assigns each `(id, start, end)` transcript row to the diarization segment
/// with maximum time overlap. Falls back to the nearest segment by start-time
/// distance when a row falls entirely in a gap between segments (VAD found
/// speech where diarization found silence). Rows without timing info are
/// skipped -- they can't be matched to a segment.
pub fn assign_speakers_to_transcripts(
    transcripts: &[(String, Option<f64>, Option<f64>)],
    segments: &[Segment],
) -> Vec<(String, i32)> {
    let mut assignments = Vec::with_capacity(transcripts.len());

    for (id, start, end) in transcripts {
        let (Some(t_start), Some(t_end)) = (*start, *end) else {
            continue;
        };

        let mut best_overlap = 0.0f64;
        let mut best_speaker: Option<i32> = None;
        for (s_start, s_end, speaker) in segments {
            let overlap = t_end.min(*s_end as f64) - t_start.max(*s_start as f64);
            if overlap > 0.0 && overlap > best_overlap {
                best_overlap = overlap;
                best_speaker = Some(*speaker);
            }
        }

        if best_speaker.is_none() {
            let mut best_distance = f64::INFINITY;
            for (s_start, _s_end, speaker) in segments {
                let distance = (t_start - *s_start as f64).abs();
                if distance < best_distance {
                    best_distance = distance;
                    best_speaker = Some(*speaker);
                }
            }
        }

        if let Some(speaker) = best_speaker {
            assignments.push((id.clone(), speaker));
        }
    }

    assignments
}

/// Finds the enrolled speaker whose voiceprint centroid is most similar to
/// `cluster_embedding`, if any exceed `voiceprint::VOICE_MATCH_THRESHOLD`.
pub fn find_best_voice_match<'a>(cluster_embedding: &[f32], enrolled: &'a [Speaker]) -> Option<(&'a Speaker, f32)> {
    let mut best: Option<(&Speaker, f32)> = None;

    for speaker in enrolled {
        let Some(voiceprint_blob) = speaker.voiceprint.as_ref() else {
            continue;
        };
        let Ok(stored_embedding) = voiceprint::blob_to_embedding(voiceprint_blob) else {
            continue;
        };

        let score = voiceprint::cosine_similarity(cluster_embedding, &stored_embedding);
        let is_better = match best {
            Some((_, best_score)) => score > best_score,
            None => true,
        };
        if is_better {
            best = Some((speaker, score));
        }
    }

    // In the diagnostics log, with no names: a voice that was not recognised is told apart from one that had nothing to be compared
    // with, and how close it came to the threshold.
    let compared = enrolled.iter().filter(|s| s.voiceprint.is_some()).count();
    match &best {
        None => crate::diag::note("voices", &format!("a voice had no saved voice prints to compare with ({} saved voices in all)", enrolled.len())),
        Some((_, score)) => crate::diag::note(
            "voices",
            &format!(
                "a voice was compared with {compared} saved voice prints: best score {score:.2}, a match needs {:.2}: {}",
                voiceprint::VOICE_MATCH_THRESHOLD,
                if *score >= voiceprint::VOICE_MATCH_THRESHOLD { "matched" } else { "no match" }
            ),
        ),
    }

    best.filter(|(_, score)| *score >= voiceprint::VOICE_MATCH_THRESHOLD)
}

/// Collapses clusters from a single diarization run that are almost certainly
/// the same speaker split apart by sherpa-onnx's clustering (e.g. a real
/// speaker's turns separated by a conversational pause landing in two
/// different pyannote clusters). Returns `segments` with merged-away cluster
/// ids rewritten to their canonical cluster's id, and `cluster_embeddings`
/// pruned down to just the surviving canonical clusters.
///
/// Greedy/first-seen: walks clusters in chronological first-appearance order
/// and merges each into the first prior cluster whose embedding is similar
/// enough. Clusters with no embedding (too little speech to fingerprint) are
/// left as-is: there's no data to justify merging them into anything.
pub fn merge_similar_clusters(
    segments: Vec<Segment>,
    cluster_embeddings: HashMap<i32, Vec<f32>>,
) -> (Vec<Segment>, HashMap<i32, Vec<f32>>) {
    if cluster_embeddings.len() < 2 {
        return (segments, cluster_embeddings);
    }

    let mut cluster_order: Vec<i32> = Vec::new();
    for (_, _, speaker) in &segments {
        if !cluster_order.contains(speaker) {
            cluster_order.push(*speaker);
        }
    }

    let mut canonical: Vec<i32> = Vec::new();
    let mut remap: HashMap<i32, i32> = HashMap::new();
    for cluster in cluster_order {
        let Some(embedding) = cluster_embeddings.get(&cluster) else {
            remap.insert(cluster, cluster);
            continue;
        };

        let best_match = canonical
            .iter()
            .filter_map(|&candidate| {
                cluster_embeddings
                    .get(&candidate)
                    .map(|candidate_embedding| (candidate, voiceprint::cosine_similarity(embedding, candidate_embedding)))
            })
            .max_by(|(_, a), (_, b)| a.total_cmp(b));

        match best_match {
            Some((canonical_id, score)) if score >= INTRA_MEETING_MERGE_THRESHOLD => {
                info!(
                    "Merging diarization cluster {} into cluster {} (intra-meeting similarity {:.3})",
                    cluster, canonical_id, score
                );
                remap.insert(cluster, canonical_id);
            }
            _ => {
                canonical.push(cluster);
                remap.insert(cluster, cluster);
            }
        }
    }

    let segments = segments
        .into_iter()
        .map(|(start, end, speaker)| (start, end, *remap.get(&speaker).unwrap_or(&speaker)))
        .collect();

    let merged_embeddings = canonical
        .into_iter()
        .filter_map(|id| cluster_embeddings.get(&id).map(|e| (id, e.clone())))
        .collect();

    (segments, merged_embeddings)
}

/// A cluster is treated as noise, not a participant, and folded into the nearest real speaker, when
/// it has under `SLIVER_MAX_SECONDS` of speech (a cough, a chair, a breath, a few mis-clustered
/// syllables), or under `SLIVER_MAX_SHARE` of all speech *and* under `SLIVER_TAIL_SECONDS`.
/// A one-person recording used to come back as "95% / 2% / 2%". The second rule exists because a
/// real 27-minute two-person call came back with nine speakers: the two people held 44% each and
/// seven clusters of 9-31 s (1-2.4%) were kept, since each was over 3 s. Their voice prints were
/// no help (similarity to the two real voices ran up to 0.59), so only speech time can tell. The
/// 45 s ceiling keeps a person who really joined in on a long recording.
const SLIVER_MAX_SECONDS: f32 = 3.0;
const SLIVER_MAX_SHARE: f32 = 0.03;
const SLIVER_TAIL_SECONDS: f32 = 45.0;

/// Most speakers one recording keeps. The rest, ranked by speech time, are folded into the
/// nearest of these as well. A long recording of unclear audio came back with 135 speakers (the
/// biggest four held most of the speech, the rest were a tail of a few lines each), and the
/// sliver rule alone cannot catch clusters that are short only next to two hours.
pub const MAX_SPEAKERS: usize = 10;

/// The target count handed to sherpa-onnx's clustering. The person's number when they gave one,
/// else `-1`, which tells the library to work the number out from the audio. A number above
/// [`MAX_SPEAKERS`] is lowered to it, because the sliver step folds the rest away anyway.
pub fn clustering_num_clusters(expected: Option<i64>) -> i32 {
    match expected {
        Some(n) if n > 0 => n.min(MAX_SPEAKERS as i64) as i32,
        _ => -1,
    }
}

/// The most voices to keep when the person gave no number but the meeting is linked to a calendar
/// event: the other invitees plus the person themself. A cap, never a target (people skip
/// meetings), so it only folds the least-spoken extra voices away. `None` when the person chose a
/// number (theirs wins) or when the event lists nobody else (nothing is known). Never above
/// [`MAX_SPEAKERS`].
pub fn speaker_cap_from_invitees(expected: Option<i64>, other_invitees: usize) -> Option<usize> {
    if matches!(expected, Some(n) if n > 0) || other_invitees == 0 {
        return None;
    }
    Some((other_invitees + 1).min(MAX_SPEAKERS))
}

/// Folds sliver clusters (see `SLIVER_MAX_SECONDS`) into a real speaker: the
/// most similar one by embedding when the sliver has one, else the one whose
/// speech is nearest in time. Does nothing if no cluster is substantial, so a
/// recording of only short utterances keeps its speakers.
pub fn absorb_sliver_clusters(
    segments: Vec<(f32, f32, i32)>,
    cluster_embeddings: HashMap<i32, Vec<f32>>,
) -> (Vec<(f32, f32, i32)>, HashMap<i32, Vec<f32>>) {
    absorb_sliver_clusters_capped(segments, cluster_embeddings, MAX_SPEAKERS)
}

/// [`absorb_sliver_clusters`] with a lower ceiling on the voices kept (clamped to
/// `1..=MAX_SPEAKERS`): past it the least-spoken clusters fold into the nearest kept one.
pub fn absorb_sliver_clusters_capped(
    segments: Vec<(f32, f32, i32)>,
    cluster_embeddings: HashMap<i32, Vec<f32>>,
    max_speakers: usize,
) -> (Vec<(f32, f32, i32)>, HashMap<i32, Vec<f32>>) {
    let max_speakers = max_speakers.clamp(1, MAX_SPEAKERS);
    let mut durations: HashMap<i32, f32> = HashMap::new();
    for (start, end, speaker) in &segments {
        *durations.entry(*speaker).or_default() += (end - start).max(0.0);
    }
    if durations.len() < 2 {
        return (segments, cluster_embeddings);
    }
    let total: f32 = durations.values().sum();
    if total <= 0.0 {
        return (segments, cluster_embeddings);
    }
    // Clusters past the cap, least speech first out. Ties go to the lower id so the result is stable.
    let mut ranked: Vec<(i32, f32)> = durations.iter().map(|(c, d)| (*c, *d)).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let over_cap: HashSet<i32> = ranked.iter().skip(max_speakers).map(|(c, _)| *c).collect();
    let is_sliver = |d: f32| d < SLIVER_MAX_SECONDS || (d < SLIVER_TAIL_SECONDS && d / total < SLIVER_MAX_SHARE);
    let folds = |c: i32, d: f32| is_sliver(d) || over_cap.contains(&c);
    let majors: Vec<i32> = durations
        .iter()
        .filter(|(c, d)| !folds(**c, **d))
        .map(|(c, _)| *c)
        .collect();
    if majors.is_empty() {
        return (segments, cluster_embeddings);
    }

    let mut remap: HashMap<i32, i32> = HashMap::new();
    for (&cluster, &d) in &durations {
        if !folds(cluster, d) {
            continue;
        }
        let by_embedding = cluster_embeddings.get(&cluster).and_then(|e| {
            majors
                .iter()
                .filter_map(|m| {
                    cluster_embeddings
                        .get(m)
                        .map(|me| (*m, voiceprint::cosine_similarity(e, me)))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(m, _)| m)
        });
        let target = by_embedding.or_else(|| {
            let sliver_start = segments
                .iter()
                .filter(|(_, _, s)| *s == cluster)
                .map(|(start, _, _)| *start)
                .fold(f32::INFINITY, f32::min);
            segments
                .iter()
                .filter(|(_, _, s)| majors.contains(s))
                .min_by(|a, b| {
                    (a.0 - sliver_start)
                        .abs()
                        .total_cmp(&(b.0 - sliver_start).abs())
                })
                .map(|(_, _, s)| *s)
        });
        if let Some(target) = target {
            info!(
                "Absorbing sliver diarization cluster {} ({:.1}s of {:.1}s) into cluster {}",
                cluster, d, total, target
            );
            remap.insert(cluster, target);
        }
    }
    if remap.is_empty() {
        return (segments, cluster_embeddings);
    }

    let segments = segments
        .into_iter()
        .map(|(start, end, speaker)| (start, end, *remap.get(&speaker).unwrap_or(&speaker)))
        .collect();
    let cluster_embeddings = cluster_embeddings
        .into_iter()
        .filter(|(c, _)| !remap.contains_key(c))
        .collect();
    (segments, cluster_embeddings)
}

// ---------------------------------------------------------------------------
// From a clustering to speakers and lines
// ---------------------------------------------------------------------------

/// How long a stored sample of a voice nobody named is kept (naming can still activate it).
pub const UNNAMED_SAMPLE_DAYS: i64 = 30;

/// Persists one `speaker_embeddings` sample for `speaker_id`. Best-effort: logs and continues on
/// failure.
///
/// `activate` recomputes the speaker's averaged voice print, which is what makes a voice
/// recognisable in later meetings (`get_enrolled_speakers` only returns speakers that have one). It
/// is true for a cluster that matched an already-named voice (reinforcing it). It is false for a
/// brand-new, unnamed cluster: the sample is kept only so that naming the voice later can activate
/// it (the audio is gone by then), and the voice is NOT matched against until someone names it.
/// Samples of voices that are never named are purged (`purge_unnamed`).
async fn persist_cluster_embedding_sample(
    pool: &SqlitePool,
    meeting_id: &str,
    speaker_id: &str,
    cluster_embedding: Option<&Vec<f32>>,
    activate: bool,
) {
    let Some(cluster_embedding) = cluster_embedding else {
        return;
    };

    let sample_id = format!("embedding-{}", Uuid::new_v4());
    let blob = voiceprint::embedding_to_blob(cluster_embedding);
    if let Err(e) =
        SpeakerEmbeddingsRepository::upsert_sample(pool, &sample_id, speaker_id, meeting_id, &blob, voiceprint::EMBEDDING_MODEL_NAME).await
    {
        warn!("Failed to persist embedding sample for speaker {}: {}", speaker_id, e);
    }
    if !activate {
        return;
    }
    if let Err(e) = SpeakersRepository::recompute_centroid(pool, speaker_id).await {
        warn!("Failed to recompute centroid for speaker {}: {}", speaker_id, e);
    }
}

/// Assigns a stable "Speaker N" (or matched-existing-speaker) id to each cluster in `segments`, in
/// first-appearance order (whoever speaks first is "Speaker 1"). A cluster that matches an enrolled
/// voice print takes that person's speaker row (and is reinforced with a new sample).
///
/// `persist_new_cluster_embeddings` (online-meeting system clusters only on the desktop) stores a
/// sample for every cluster, matched or not; legacy mode only reinforces matched ones.
pub async fn label_and_persist_clusters(
    pool: &SqlitePool,
    meeting_id: &str,
    segments: &[Segment],
    cluster_embeddings: &HashMap<i32, Vec<f32>>,
    enrolled: &[Speaker],
    persist_new_cluster_embeddings: bool,
) -> Result<(Vec<i32>, HashMap<i32, String>)> {
    let mut cluster_order: Vec<i32> = Vec::new();
    for (_, _, speaker) in segments {
        if !cluster_order.contains(speaker) {
            cluster_order.push(*speaker);
        }
    }

    // Pre-resolve which clusters match an already-known speaker. The generic "Speaker N" numbering
    // handed to genuinely new clusters must skip any name already claimed by a matched speaker in
    // this same run, or an old enrolled "Speaker 3" and a brand-new cluster could both be "Speaker 3".
    let matches: HashMap<i32, (&Speaker, f32)> = cluster_order
        .iter()
        .filter_map(|cluster| {
            let embedding = cluster_embeddings.get(cluster)?;
            let (speaker, score) = find_best_voice_match(embedding, enrolled)?;
            Some((*cluster, (speaker, score)))
        })
        .collect();
    let mut used_names: HashSet<String> = matches.values().map(|(speaker, _)| speaker.display_name.clone()).collect();

    let mut speaker_ids: HashMap<i32, String> = HashMap::new();
    let mut next_new_speaker_number = 1usize;
    for cluster in &cluster_order {
        let cluster_embedding = cluster_embeddings.get(cluster);

        let speaker_id = if let Some((matched_speaker, score)) = matches.get(cluster) {
            info!(
                "Matched cluster {} in meeting {} to existing speaker {} (score {:.3})",
                cluster, meeting_id, matched_speaker.display_name, score
            );
            persist_cluster_embedding_sample(pool, meeting_id, &matched_speaker.id, cluster_embedding, true).await;
            matched_speaker.id.clone()
        } else {
            let mut display_name = format!("Speaker {}", next_new_speaker_number);
            while used_names.contains(&display_name) {
                next_new_speaker_number += 1;
                display_name = format!("Speaker {}", next_new_speaker_number);
            }
            next_new_speaker_number += 1;
            used_names.insert(display_name.clone());

            let speaker_id = format!("speaker-{}", Uuid::new_v4());
            SpeakersRepository::create_speaker(pool, &speaker_id, &display_name)
                .await
                .map_err(|e| anyhow!("Failed to create speaker row: {}", e))?;
            if persist_new_cluster_embeddings {
                persist_cluster_embedding_sample(pool, meeting_id, &speaker_id, cluster_embedding, false).await;
            }
            speaker_id
        };

        speaker_ids.insert(*cluster, speaker_id);
    }

    Ok((cluster_order, speaker_ids))
}

/// Turns a clustering of one session into its speakers: names the voices (or recognises enrolled
/// ones when `remember` is on), assigns each transcript line to a voice and sets
/// `meetings.diarization_status = 'completed'`, all as the Session screen reads them. Returns the
/// number of speakers.
pub async fn apply_clustering(
    pool: &SqlitePool,
    meeting_id: &str,
    remember: bool,
    segments: Vec<Segment>,
    cluster_embeddings: HashMap<i32, Vec<f32>>,
) -> Result<usize> {
    if segments.is_empty() {
        return Err(anyhow!("Diarization produced no segments for meeting {}", meeting_id));
    }
    // "Remember voices" off (Settings > Privacy): nothing is matched against old voice prints and
    // no new one is stored, so every voice stays an anonymous "Speaker N" in each meeting.
    let enrolled = if remember {
        SpeakersRepository::get_enrolled_speakers(pool).await.map_err(|e| anyhow!("Failed to load enrolled speakers: {}", e))?
    } else {
        Vec::new()
    };

    // Voice data stays with voices someone named: clear the prints of unnamed voices and drop their
    // stale samples. Best-effort.
    if let Err(e) = SpeakerEmbeddingsRepository::purge_unnamed(pool, chrono::Duration::days(UNNAMED_SAMPLE_DAYS)).await {
        warn!("Failed to purge the voice data of unnamed speakers: {}", e);
    }

    // A new voice keeps a sample (no voice print) so naming it later can activate it: the audio is
    // gone by then. Only while Remember voices is on.
    let (cluster_order, speaker_ids) =
        label_and_persist_clusters(pool, meeting_id, &segments, &cluster_embeddings, &enrolled, remember).await?;

    let transcripts: Vec<Transcript> =
        sqlx::query_as::<_, Transcript>("SELECT * FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time ASC")
            .bind(meeting_id)
            .fetch_all(pool)
            .await
            .map_err(|e| anyhow!("Failed to fetch transcripts: {}", e))?;
    let windows: Vec<(String, Option<f64>, Option<f64>)> =
        transcripts.into_iter().map(|t| (t.id, t.audio_start_time, t.audio_end_time)).collect();

    let assignments: Vec<(String, String)> = assign_speakers_to_transcripts(&windows, &segments)
        .into_iter()
        .filter_map(|(transcript_id, cluster)| speaker_ids.get(&cluster).map(|speaker_id| (transcript_id, speaker_id.clone())))
        .collect();

    let assigned = SpeakersRepository::assign_transcript_speakers(pool, meeting_id, &assignments)
        .await
        .map_err(|e| anyhow!("Failed to assign speakers to transcripts: {}", e))?;
    info!(
        "Diarization complete for meeting {}: {} speakers, {} transcript rows labeled",
        meeting_id,
        cluster_order.len(),
        assigned
    );
    Ok(cluster_order.len())
}

// ---------------------------------------------------------------------------
// The job
// ---------------------------------------------------------------------------

/// Runs diarization for a session: sets `running`, does the work, then `completed` (by
/// [`apply_clustering`]), `failed`, or `unavailable` when the models could not be fetched. Always
/// emits `diarization-complete` or `diarization-error`. Jobs run one at a time.
///
/// A session with no timed transcript lines has nothing to label: it stays `pending` and returns 0
/// (a later "transcribe the rest" can run it again).
pub async fn run_diarization(host: &dyn Host, pool: &SqlitePool, meeting_id: &str) -> Result<usize> {
    let _count = JobCount::new();
    let _turn = TURN.lock().await;

    let (timed,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM transcripts WHERE meeting_id = ? AND audio_start_time IS NOT NULL AND audio_end_time IS NOT NULL",
    )
    .bind(meeting_id)
    .fetch_one(pool)
    .await
    .map_err(|e| anyhow!("Failed to read the transcript: {}", e))?;
    if timed == 0 {
        info!("Meeting {} has no timed transcript lines; nothing to diarize", meeting_id);
        return Ok(0);
    }

    // The length the transcript covers; a long take is left alone rather than decoded whole.
    let (covered,): (Option<f64>,) = sqlx::query_as("SELECT MAX(audio_end_time) FROM transcripts WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_one(pool)
        .await
        .map_err(|e| anyhow!("Failed to read the transcript: {}", e))?;
    let duration = covered.unwrap_or(0.0);
    let started = std::time::Instant::now();
    loop {
        match gate(duration, device_ram_mib(), crate::llm::builtin::is_generating()) {
            Gate::Run => break,
            Gate::TooLong => {
                info!("Meeting {} is {:.0} s: too long to identify speakers on this device; leaving them unnamed", meeting_id, duration);
                return Ok(skip(host, pool, meeting_id, "too_long").await);
            }
            Gate::WaitForWriteUp if started.elapsed() >= WRITE_UP_WAIT => {
                return Ok(skip(host, pool, meeting_id, "write_up_busy").await);
            }
            Gate::WaitForWriteUp => tokio::time::sleep(std::time::Duration::from_secs(2)).await,
        }
    }

    if let Err(e) = MeetingsRepository::set_diarization_status(pool, meeting_id, "running").await {
        error!("Failed to set diarization_status = running for meeting {}: {}", meeting_id, e);
    }

    let result = run_inner(host, pool, meeting_id).await;
    match &result {
        Ok(speaker_count) => {
            host.emit("diarization-complete", json!(DiarizationComplete { meeting_id: meeting_id.to_string(), speaker_count: *speaker_count }));
        }
        Err(e) => {
            error!("Diarization failed for meeting {}: {}", meeting_id, e);
            let status = if e.downcast_ref::<ModelsUnavailable>().is_some() { "unavailable" } else { "failed" };
            if let Err(set_err) = MeetingsRepository::set_diarization_status(pool, meeting_id, status).await {
                error!("Failed to set diarization_status = {} for meeting {}: {}", status, meeting_id, set_err);
            }
            host.emit("diarization-error", json!(DiarizationError { meeting_id: meeting_id.to_string(), error: e.to_string() }));
        }
    }
    result
}

/// A refusal is not a failure: the take is complete, its speakers just stay unnamed. The status is
/// `unavailable` (so nothing retries it) and no error is emitted.
async fn skip(host: &dyn Host, pool: &SqlitePool, meeting_id: &str, reason: &str) -> usize {
    if let Err(e) = MeetingsRepository::set_diarization_status(pool, meeting_id, "unavailable").await {
        error!("Failed to set diarization_status = unavailable for meeting {}: {}", meeting_id, e);
    }
    host.emit("diarization-skipped", json!({ "meetingId": meeting_id, "reason": reason }));
    0
}

/// The models are not on the device and could not be downloaded; the status is `unavailable`
/// rather than `failed` (nothing went wrong with the audio).
#[derive(Debug)]
pub struct ModelsUnavailable(pub String);

impl std::fmt::Display for ModelsUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ModelsUnavailable {}

#[cfg(not(feature = "diarization"))]
async fn run_inner(_host: &dyn Host, _pool: &SqlitePool, _meeting_id: &str) -> Result<usize> {
    Err(ModelsUnavailable("Speaker recognition is not part of this build".to_string()).into())
}

#[cfg(feature = "diarization")]
pub use offline::{diarize_samples, ensure_diarization_models, diarization_models_present};

#[cfg(feature = "diarization")]
async fn run_inner(host: &dyn Host, pool: &SqlitePool, meeting_id: &str) -> Result<usize> {
    emit_progress(host, meeting_id, "locating_audio", 0, "Locating meeting audio...");
    let meeting = MeetingsRepository::get_meeting_metadata(pool, meeting_id)
        .await
        .map_err(|e| anyhow!("Failed to load meeting: {}", e))?
        .ok_or_else(|| anyhow!("Meeting not found: {}", meeting_id))?;
    let folder = meeting.folder_path.clone().ok_or_else(|| anyhow!("Meeting {} has no folder_path", meeting_id))?;
    let audio = crate::audio_files::find_audio_file(&std::path::PathBuf::from(folder))?;

    let (seg_model, embed_model) = ensure_diarization_models(host, meeting_id)
        .await
        .map_err(|e| anyhow::Error::new(ModelsUnavailable(format!("The speaker models are not available: {e}"))))?;

    emit_progress(host, meeting_id, "decoding", 10, "Decoding audio file...");
    let samples = tokio::task::spawn_blocking(move || crate::engines::audio16k::decode_16k_mono(&audio))
        .await
        .map_err(|e| anyhow!("Decode task panicked: {}", e))??;
    info!("Decoded {} samples for diarization on meeting {}", samples.len(), meeting_id);

    emit_progress(host, meeting_id, "diarizing", 30, "Identifying speakers...");
    let (segments, embeddings) = diarize_samples(
        samples,
        seg_model,
        embed_model,
        meeting_id.to_string(),
        clustering_num_clusters(meeting.expected_speaker_count),
        speaker_cap_from_invitees(
            meeting.expected_speaker_count,
            crate::database::repositories::recording_extras::CalendarEventLink::invitee_count(pool, meeting_id).await,
        ),
    )
    .await?;

    emit_progress(host, meeting_id, "labeling", 70, "Labeling speakers...");
    let remember = crate::settings::store::remember_voices(&host.app_data_dir());
    emit_progress(host, meeting_id, "assigning", 85, "Assigning speakers to transcript...");
    let count = apply_clustering(pool, meeting_id, remember, segments, embeddings).await?;
    emit_progress(host, meeting_id, "complete", 100, "Diarization complete");
    Ok(count)
}

#[cfg(feature = "diarization")]
mod offline {
    use super::*;
    use sherpa_onnx::{
        FastClusteringConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig, OfflineSpeakerSegmentationModelConfig,
        OfflineSpeakerSegmentationPyannoteModelConfig, SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig,
    };
    use std::path::{Path, PathBuf};

    fn diarization_models_dir(host: &dyn Host) -> Result<PathBuf> {
        let dir = crate::onboarding::speech::models_dir(host).join("diarization");
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// Where the two models are, if both are on the device.
    pub fn diarization_models_present(host: &dyn Host) -> Option<(PathBuf, PathBuf)> {
        let dir = crate::onboarding::speech::models_dir(host).join("diarization");
        let seg = dir.join(SEGMENTATION_DIR_NAME).join(SEGMENTATION_MODEL_FILE);
        let embed = dir.join(EMBEDDING_MODEL_FILE);
        (seg.exists() && embed.exists()).then_some((seg, embed))
    }

    async fn download_file(url: &str, dest: &Path) -> Result<()> {
        // A release can fetch from our own storage instead of upstream (`crate::mirror`).
        let response = reqwest::get(crate::mirror::rewrite(url)).await?.error_for_status()?;
        let bytes = response.bytes().await?;
        let tmp = dest.with_extension("part");
        tokio::fs::write(&tmp, &bytes).await?;
        tokio::fs::rename(&tmp, dest).await?;
        Ok(())
    }

    /// Downloads and extracts the fixed segmentation + embedding model pair if not already present,
    /// returning `(segmentation model, embedding model)`.
    pub async fn ensure_diarization_models(host: &dyn Host, meeting_id: &str) -> Result<(PathBuf, PathBuf)> {
        let models_dir = diarization_models_dir(host)?;

        let seg_model_path = models_dir.join(SEGMENTATION_DIR_NAME).join(SEGMENTATION_MODEL_FILE);
        if !seg_model_path.exists() {
            emit_progress(host, meeting_id, "downloading_models", 0, "Downloading speaker segmentation model...");
            let archive_path = models_dir.join("segmentation.tar.bz2");
            download_file(SEGMENTATION_ARCHIVE_URL, &archive_path).await?;

            let extract_dir = models_dir.clone();
            let archive = archive_path.clone();
            tokio::task::spawn_blocking(move || -> Result<()> {
                let file = std::fs::File::open(&archive)?;
                let decompressed = bzip2::read::BzDecoder::new(file);
                let mut archive = tar::Archive::new(decompressed);
                archive.unpack(&extract_dir)?;
                Ok(())
            })
            .await
            .map_err(|e| anyhow!("Extract task panicked: {}", e))??;
            let _ = std::fs::remove_file(&archive_path);

            if !seg_model_path.exists() {
                return Err(anyhow!("Segmentation model archive did not contain expected file: {}", seg_model_path.display()));
            }
        }

        let embed_model_path = models_dir.join(EMBEDDING_MODEL_FILE);
        if !embed_model_path.exists() {
            emit_progress(host, meeting_id, "downloading_models", 10, "Downloading speaker embedding model...");
            download_file(EMBEDDING_MODEL_URL, &embed_model_path).await?;
        }

        Ok((seg_model_path, embed_model_path))
    }

    /// Runs sherpa-onnx offline clustering over 16 kHz mono `samples`, then computes a per-cluster
    /// voice-match embedding and merges same-run clusters that are almost certainly the same
    /// speaker (see [`merge_similar_clusters`]). Returns the segments (sorted by start) and the
    /// embedding of each surviving cluster that had enough speech to fingerprint.
    pub async fn diarize_samples(
        samples: Vec<f32>,
        seg_model_path: PathBuf,
        embed_model_path: PathBuf,
        meeting_id: String,
        num_clusters: i32,
        speaker_cap: Option<usize>,
    ) -> Result<(Vec<Segment>, HashMap<i32, Vec<f32>>)> {
        tokio::task::spawn_blocking(move || -> Result<(Vec<Segment>, HashMap<i32, Vec<f32>>)> {
            let config = OfflineSpeakerDiarizationConfig {
                segmentation: OfflineSpeakerSegmentationModelConfig {
                    pyannote: OfflineSpeakerSegmentationPyannoteModelConfig { model: Some(seg_model_path.to_string_lossy().into_owned()) },
                    num_threads: DIARIZATION_THREADS,
                    ..Default::default()
                },
                embedding: SpeakerEmbeddingExtractorConfig {
                    model: Some(embed_model_path.to_string_lossy().into_owned()),
                    num_threads: DIARIZATION_THREADS,
                    ..Default::default()
                },
                clustering: FastClusteringConfig { num_clusters, threshold: 0.5 },
                ..Default::default()
            };

            let sd = OfflineSpeakerDiarization::create(&config)
                .ok_or_else(|| anyhow!("Failed to initialize offline speaker diarization for meeting {}", meeting_id))?;
            let result = sd
                .process(&samples)
                .ok_or_else(|| anyhow!("Diarization failed to process audio for meeting {}", meeting_id))?;
            let segments: Vec<Segment> = result.sort_by_start_time().into_iter().map(|s| (s.start, s.end, s.speaker)).collect();

            // Always computed: used both for cross-meeting voice matching against enrolled
            // speakers, and to merge same-run clusters that are one over-segmented speaker.
            let mut cluster_embeddings: HashMap<i32, Vec<f32>> = HashMap::new();
            if !segments.is_empty() {
                let mut cluster_ranges: HashMap<i32, Vec<(usize, usize)>> = HashMap::new();
                for (start, end, speaker) in &segments {
                    let start_idx = ((*start as f64 * 16000.0) as usize).min(samples.len());
                    let end_idx = ((*end as f64 * 16000.0) as usize).min(samples.len());
                    if end_idx > start_idx {
                        cluster_ranges.entry(*speaker).or_default().push((start_idx, end_idx));
                    }
                }

                let extractor_config =
                    SpeakerEmbeddingExtractorConfig { model: Some(embed_model_path.to_string_lossy().into_owned()), ..Default::default() };
                if let Some(extractor) = SpeakerEmbeddingExtractor::create(&extractor_config) {
                    for (speaker, ranges) in &cluster_ranges {
                        let total_samples: usize = ranges.iter().map(|(start, end)| end - start).sum();
                        if (total_samples as f32 / 16000.0) < voiceprint::MIN_ENROLLMENT_SECONDS {
                            continue;
                        }
                        let mut concatenated = Vec::with_capacity(total_samples);
                        for (start, end) in ranges {
                            concatenated.extend_from_slice(&samples[*start..*end]);
                        }
                        if let Some(embedding) = voiceprint::compute_embedding_chunked(&extractor, 16000, &concatenated) {
                            cluster_embeddings.insert(*speaker, embedding);
                        }
                    }
                } else {
                    warn!("Failed to initialize speaker embedding extractor for voice matching on meeting {}", meeting_id);
                }
            }

            // Numbers for the diagnostics log, taken at each step (see `speaker_numbers`).
            let found = crate::engines::speaker_numbers::VoiceStats::of_clusters(&segments, &cluster_embeddings);
            let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);
            let merged_voices = segments.iter().map(|(_, _, voice)| *voice).collect::<HashSet<i32>>().len();
            let (segments, cluster_embeddings) = absorb_sliver_clusters_capped(segments, cluster_embeddings, speaker_cap.unwrap_or(MAX_SPEAKERS));
            let kept = crate::engines::speaker_numbers::VoiceStats::of_clusters(&segments, &cluster_embeddings);
            crate::engines::speaker_numbers::note_device_run(
                crate::engines::speaker_numbers::device_asked(num_clusters, speaker_cap),
                &found,
                merged_voices,
                &kept,
            );
            Ok((segments, cluster_embeddings))
        })
        .await
        .map_err(|e| anyhow!("Diarization task panicked: {}", e))?
    }
}

/// What the host calls once a take or an import has been saved: starts diarization in the
/// background and returns at once. Does nothing without the `diarization` feature, or for a
/// session that already has speakers (a transcript file with named speakers). Failures set
/// `meetings.diarization_status` and emit `diarization-error`; they never reach the caller.
pub fn spawn_after_save(host: std::sync::Arc<dyn Host>, pool: SqlitePool, meeting_id: String) {
    if !cfg!(feature = "diarization") {
        return;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        warn!("No async runtime to diarize meeting {} on", meeting_id);
        return;
    };
    handle.spawn(async move {
        let status: Option<String> =
            sqlx::query_scalar("SELECT diarization_status FROM meetings WHERE id = ?").bind(&meeting_id).fetch_optional(&pool).await.ok().flatten();
        if status.as_deref() != Some("pending") {
            return;
        }
        let _ = run_diarization(host.as_ref(), &pool, &meeting_id).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[test]
    fn long_takes_are_refused_by_device_memory_and_write_up_is_waited_for() {
        let min = 60.0;
        assert_eq!(gate(25.0 * min, Some(3800), false), Gate::Run);
        assert_eq!(gate(35.0 * min, Some(3800), false), Gate::TooLong, "a 4 GB phone: 30 min");
        assert_eq!(gate(50.0 * min, Some(5800), false), Gate::Run);
        assert_eq!(gate(70.0 * min, Some(5800), false), Gate::TooLong, "a 6 GB phone: 60 min");
        assert_eq!(gate(110.0 * min, Some(7600), false), Gate::Run);
        assert_eq!(gate(130.0 * min, None, false), Gate::TooLong, "even a desktop has a cap");
        assert_eq!(gate(10.0 * min, Some(7600), true), Gate::WaitForWriteUp);
        assert_eq!(gate(500.0 * min, Some(7600), true), Gate::TooLong, "too long wins: it will never run");
    }

    #[test]
    fn the_persons_count_is_used_and_auto_stays_auto() {
        assert_eq!(clustering_num_clusters(Some(6)), 6);
        assert_eq!(clustering_num_clusters(None), -1, "auto still lets the library work it out");
        assert_eq!(clustering_num_clusters(Some(0)), -1, "0 is not a count");
        assert_eq!(clustering_num_clusters(Some(40)), MAX_SPEAKERS as i32, "above the cap the number is lowered");
    }

    #[test]
    fn test_assign_speakers_max_overlap() {
        // Transcript row [0, 5] overlaps segment A [0,3] by 3s and segment B [3,6] by 2s -> picks A.
        let transcripts = vec![("t1".to_string(), Some(0.0), Some(5.0))];
        let segments = vec![(0.0f32, 3.0f32, 0i32), (3.0f32, 6.0f32, 1i32)];
        assert_eq!(assign_speakers_to_transcripts(&transcripts, &segments), vec![("t1".to_string(), 0)]);
    }

    #[test]
    fn test_assign_speakers_spanning_two_turns_picks_larger_overlap() {
        let transcripts = vec![("t1".to_string(), Some(2.0), Some(10.0))];
        let segments = vec![(0.0f32, 3.0f32, 0i32), (3.0f32, 12.0f32, 1i32)];
        assert_eq!(assign_speakers_to_transcripts(&transcripts, &segments), vec![("t1".to_string(), 1)]);
    }

    #[test]
    fn test_assign_speakers_fallback_to_nearest_when_no_overlap() {
        let transcripts = vec![("t1".to_string(), Some(10.0), Some(11.0))];
        let segments = vec![(0.0f32, 5.0f32, 0i32), (20.0f32, 25.0f32, 1i32)];
        // |10-0|=10 vs |10-20|=10 -- tie goes to whichever is found first (segment 0).
        assert_eq!(assign_speakers_to_transcripts(&transcripts, &segments), vec![("t1".to_string(), 0)]);
    }

    #[test]
    fn test_assign_speakers_fallback_picks_closer_segment() {
        let transcripts = vec![("t1".to_string(), Some(18.0), Some(19.0))];
        let segments = vec![(0.0f32, 5.0f32, 0i32), (20.0f32, 25.0f32, 1i32)];
        assert_eq!(assign_speakers_to_transcripts(&transcripts, &segments), vec![("t1".to_string(), 1)]);
    }

    #[test]
    fn test_assign_speakers_skips_rows_without_timing() {
        let transcripts = vec![("t1".to_string(), None, None), ("t2".to_string(), Some(0.0), Some(1.0))];
        let segments = vec![(0.0f32, 2.0f32, 0i32)];
        assert_eq!(assign_speakers_to_transcripts(&transcripts, &segments), vec![("t2".to_string(), 0)]);
    }

    #[test]
    fn test_merge_similar_clusters_merges_above_threshold() {
        let segments = vec![(0.0f32, 5.0f32, 0i32), (10.0f32, 15.0f32, 1i32), (20.0f32, 25.0f32, 2i32)];
        let mut cluster_embeddings = HashMap::new();
        cluster_embeddings.insert(0, vec![1.0f32, 0.0, 0.0]);
        cluster_embeddings.insert(1, vec![0.0f32, 1.0, 0.0]);
        cluster_embeddings.insert(2, vec![0.9f32, 0.1, 0.0]);

        let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);

        let speakers: Vec<i32> = segments.iter().map(|(_, _, s)| *s).collect();
        assert_eq!(speakers, vec![0, 1, 0]);
        assert_eq!(cluster_embeddings.len(), 2);
    }

    #[test]
    fn test_merge_similar_clusters_leaves_distinct_speakers_alone() {
        let segments = vec![(0.0f32, 5.0f32, 0i32), (10.0f32, 15.0f32, 1i32)];
        let mut cluster_embeddings = HashMap::new();
        cluster_embeddings.insert(0, vec![1.0f32, 0.0]);
        cluster_embeddings.insert(1, vec![0.0f32, 1.0]);
        let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);
        let speakers: Vec<i32> = segments.iter().map(|(_, _, s)| *s).collect();
        assert_eq!(speakers, vec![0, 1]);
        assert_eq!(cluster_embeddings.len(), 2);
    }

    #[test]
    fn test_merge_similar_clusters_skips_clusters_without_embeddings() {
        let segments = vec![(0.0f32, 5.0f32, 0i32), (6.0f32, 6.4f32, 1i32), (10.0f32, 15.0f32, 2i32)];
        let mut cluster_embeddings = HashMap::new();
        cluster_embeddings.insert(0, vec![1.0f32, 0.0, 0.0]);
        cluster_embeddings.insert(2, vec![0.9f32, 0.1, 0.0]);
        let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);
        let speakers: Vec<i32> = segments.iter().map(|(_, _, s)| *s).collect();
        assert_eq!(speakers, vec![0, 1, 0]);
        assert_eq!(cluster_embeddings.len(), 1);
    }

    #[test]
    fn test_absorb_sliver_clusters_folds_noise_into_main_speaker() {
        let segments = vec![(0.0, 50.0, 0), (50.0, 51.0, 1), (51.0, 70.0, 0), (70.0, 71.0, 2)];
        let (segs, emb) = absorb_sliver_clusters(segments, HashMap::new());
        assert!(segs.iter().all(|(_, _, s)| *s == 0));
        assert!(emb.is_empty());
    }

    #[test]
    fn test_absorb_caps_the_speakers_and_folds_the_tail_into_the_nearest_big_one() {
        // 12 clusters of about 100 s each, back to back: none is a sliver, so only the cap can fold the last two.
        let mut segments: Vec<(f32, f32, i32)> = Vec::new();
        for c in 0..12 {
            let start = c as f32 * 100.0;
            // Cluster c gets 100 s - c, so the order by speech time is 0, 1, 2 ...
            segments.push((start, start + 100.0 - c as f32, c));
        }
        let (segs, _) = absorb_sliver_clusters(segments, HashMap::new());
        let kept: HashSet<i32> = segs.iter().map(|s| s.2).collect();
        assert_eq!(kept.len(), MAX_SPEAKERS, "no more than the cap survive");
        assert!(kept.iter().all(|c| *c < MAX_SPEAKERS as i32), "the ones with most speech survive");
        // Cluster 10 starts at 1000 s: the nearest kept cluster by start is 9 (starts at 900 s).
        assert!(segs.iter().any(|s| (s.0 - 1000.0).abs() < 0.1 && s.2 == 9));
    }

    #[test]
    fn the_invitee_cap_is_the_invitees_plus_the_person_and_never_beats_a_chosen_number() {
        assert_eq!(speaker_cap_from_invitees(None, 1), Some(2));
        assert_eq!(speaker_cap_from_invitees(None, 2), Some(3));
        assert_eq!(speaker_cap_from_invitees(None, 40), Some(MAX_SPEAKERS), "never above the app's own ceiling");
        assert_eq!(speaker_cap_from_invitees(None, 0), None, "an event that lists nobody says nothing");
        assert_eq!(speaker_cap_from_invitees(Some(4), 2), None, "the person's number wins");
        assert_eq!(speaker_cap_from_invitees(Some(0), 2), Some(3), "zero is not a choice");
    }

    #[test]
    fn a_two_invitee_cap_leaves_at_most_three_voices() {
        // Five real speakers (none a sliver) in a meeting linked to a two-person event.
        let mut segments: Vec<(f32, f32, i32)> = Vec::new();
        for c in 0..5 {
            let start = c as f32 * 200.0;
            segments.push((start, start + 200.0 - c as f32 * 10.0, c));
        }
        let (segs, _) = absorb_sliver_clusters_capped(segments.clone(), HashMap::new(), 3);
        let kept: HashSet<i32> = segs.iter().map(|s| s.2).collect();
        assert_eq!(kept, HashSet::from([0, 1, 2]), "the three who spoke most stay");
        // No cap behaves as before: all five stay.
        let (segs, _) = absorb_sliver_clusters(segments, HashMap::new());
        assert_eq!(segs.iter().map(|s| s.2).collect::<HashSet<_>>().len(), 5);
    }

    #[test]
    fn a_cap_keeps_a_meeting_with_fewer_voices_than_the_cap() {
        let segments = vec![(0.0f32, 500.0f32, 0i32), (500.0, 900.0, 1)];
        let (segs, _) = absorb_sliver_clusters_capped(segments.clone(), HashMap::new(), 5);
        assert_eq!(segs, segments, "a cap, not a target: people skip meetings");
    }

    #[test]
    fn test_absorb_leaves_a_normal_meeting_alone() {
        let segments = vec![(0.0f32, 600.0f32, 0i32), (600.0, 900.0, 1), (900.0, 1000.0, 2), (1000.0, 1040.0, 3)];
        let (segs, _) = absorb_sliver_clusters(segments.clone(), HashMap::new());
        assert_eq!(segs, segments, "four real speakers, none a sliver, under the cap");
    }

    #[test]
    fn test_absorb_folds_the_tail_of_short_clusters_in_a_two_person_call() {
        // Two people of ~560 s each, and eight clusters of 9-31 s (the shape of a real 27-minute call).
        let mut segments = vec![(0.0f32, 560.0f32, 0i32), (560.0, 1120.0, 1)];
        for (i, d) in [31.0f32, 31.0, 18.0, 17.0, 17.0, 13.0, 9.0, 9.0].iter().enumerate() {
            let start = 1120.0 + i as f32 * 40.0;
            segments.push((start, start + d, 2 + i as i32));
        }
        let (segs, _) = absorb_sliver_clusters(segments, HashMap::new());
        let kept: HashSet<i32> = segs.iter().map(|s| s.2).collect();
        assert_eq!(kept, HashSet::from([0, 1]), "only the two people remain");
    }

    #[test]
    fn test_absorb_keeps_a_third_person_who_really_spoke() {
        let segments = vec![(0.0f32, 500.0f32, 0i32), (500.0, 900.0, 1), (900.0, 1000.0, 2)];
        let (segs, _) = absorb_sliver_clusters(segments.clone(), HashMap::new());
        assert_eq!(segs, segments);
    }

    #[test]
    fn test_absorb_sliver_clusters_keeps_real_second_speaker() {
        let segments = vec![(0.0, 30.0, 0), (30.0, 50.0, 1)];
        let (segs, _) = absorb_sliver_clusters(segments, HashMap::new());
        assert!(segs.iter().any(|(_, _, s)| *s == 1));
    }

    #[test]
    fn test_merge_similar_clusters_real_meeting_regression() {
        // The two NeMo TitaNet embeddings sherpa-onnx actually produced for a solo external speaker
        // whose voice was over-segmented across a pause. Cosine similarity ~0.7146: above
        // INTRA_MEETING_MERGE_THRESHOLD (0.6), below the cross-meeting 0.75.
        const FIXTURE: &[u8] = include_bytes!("testdata/regression_split_speaker_embeddings.bin");
        let speaker_1 = voiceprint::blob_to_embedding(&FIXTURE[..768]).unwrap();
        let speaker_3 = voiceprint::blob_to_embedding(&FIXTURE[768..]).unwrap();
        assert_eq!(speaker_1.len(), 192);
        assert_eq!(speaker_3.len(), 192);
        let similarity = voiceprint::cosine_similarity(&speaker_1, &speaker_3);
        assert!((0.6..0.75).contains(&similarity), "fixture similarity {} drifted", similarity);

        let segments = vec![(14.61f32, 38.59f32, 1i32), (39.78f32, 47.92f32, 3i32)];
        let mut cluster_embeddings = HashMap::new();
        cluster_embeddings.insert(1, speaker_1);
        cluster_embeddings.insert(3, speaker_3);
        let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);
        let speakers: Vec<i32> = segments.iter().map(|(_, _, s)| *s).collect();
        assert_eq!(speakers, vec![1, 1]);
        assert_eq!(cluster_embeddings.len(), 1);
    }

    async fn seed_meeting(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'Standup', 'now', 'now')")
            .execute(pool)
            .await
            .unwrap();
        for (id, start, end) in [("t1", 0.0, 4.0), ("t2", 4.5, 9.0), ("t3", 9.5, 12.0)] {
            sqlx::query(
                "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration) VALUES (?, 'm1', 'x', '10:00:00', ?, ?, ?)",
            )
            .bind(id)
            .bind(start)
            .bind(end)
            .bind(end - start)
            .execute(pool)
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn a_clustering_becomes_named_speakers_and_labelled_lines() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        let segments = vec![(0.0f32, 4.2f32, 0i32), (4.3f32, 9.2f32, 1i32), (9.3f32, 12.0f32, 0i32)];

        let count = apply_clustering(&pool, "m1", true, segments, HashMap::new()).await.unwrap();
        assert_eq!(count, 2);

        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT t.id, s.display_name FROM transcripts t LEFT JOIN speakers s ON s.id = t.speaker_id WHERE t.meeting_id = 'm1' ORDER BY t.audio_start_time",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let names: Vec<_> = rows.iter().map(|(_, n)| n.clone().unwrap()).collect();
        assert_eq!(names, vec!["Speaker 1", "Speaker 2", "Speaker 1"]);

        let (status,): (String,) = sqlx::query_as("SELECT diarization_status FROM meetings WHERE id = 'm1'").fetch_one(&pool).await.unwrap();
        assert_eq!(status, "completed");
    }

    #[tokio::test]
    async fn an_enrolled_voice_is_recognised_in_a_new_meeting() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        // Mette was named in an earlier meeting; her voice print is the embedding below.
        let print = vec![1.0f32, 0.0, 0.0, 0.0];
        sqlx::query("INSERT INTO speakers (id, display_name, voiceprint, embedding_model, created_at, updated_at) VALUES ('sp-mette', 'Mette', ?, 'm', ?, ?)")
            .bind(voiceprint::embedding_to_blob(&print))
            .bind(chrono::Utc::now())
            .bind(chrono::Utc::now())
            .execute(&pool)
            .await
            .unwrap();

        let segments = vec![(0.0f32, 4.2f32, 0i32), (4.3f32, 9.2f32, 1i32), (9.3f32, 12.0f32, 0i32)];
        let mut embeddings = HashMap::new();
        embeddings.insert(0, vec![0.98f32, 0.05, 0.0, 0.0]); // Mette
        embeddings.insert(1, vec![0.0f32, 1.0, 0.0, 0.0]); // a stranger

        apply_clustering(&pool, "m1", true, segments.clone(), embeddings.clone()).await.unwrap();
        let first: Option<String> = sqlx::query_scalar("SELECT speaker_id FROM transcripts WHERE id = 't1'").fetch_one(&pool).await.unwrap();
        assert_eq!(first.as_deref(), Some("sp-mette"));
        let second: String =
            sqlx::query_scalar("SELECT s.display_name FROM transcripts t JOIN speakers s ON s.id = t.speaker_id WHERE t.id = 't2'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(second, "Speaker 1", "the stranger is numbered from 1 and does not take Mette's name");

        // With "Remember voices" off nobody is matched: every voice is anonymous.
        sqlx::query("UPDATE transcripts SET speaker_id = NULL").execute(&pool).await.unwrap();
        apply_clustering(&pool, "m1", false, segments, embeddings).await.unwrap();
        let first: String =
            sqlx::query_scalar("SELECT s.display_name FROM transcripts t JOIN speakers s ON s.id = t.speaker_id WHERE t.id = 't1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(first.starts_with("Speaker "), "got {first}");
    }

    #[tokio::test]
    async fn an_empty_clustering_is_an_error_not_a_status() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        assert!(apply_clustering(&pool, "m1", true, Vec::new(), HashMap::new()).await.is_err());
    }

    async fn voice_fixture(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('mv', 'M', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('sp-new', 'Speaker 1', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_new_unnamed_cluster_keeps_a_sample_but_gets_no_voice_print() {
        let pool = test_pool().await;
        voice_fixture(&pool).await;
        persist_cluster_embedding_sample(&pool, "mv", "sp-new", Some(&vec![0.5f32, 0.25, 0.125]), false).await;

        let (samples,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speaker_embeddings WHERE speaker_id = 'sp-new'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(samples, 1);
        // No voice print: this voice is not matched against in later meetings until it is named.
        assert!(SpeakersRepository::get_enrolled_speakers(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_cluster_that_matched_a_named_voice_reinforces_its_print() {
        let pool = test_pool().await;
        voice_fixture(&pool).await;
        persist_cluster_embedding_sample(&pool, "mv", "sp-new", Some(&vec![0.5f32, 0.25, 0.125]), true).await;
        assert_eq!(SpeakersRepository::get_enrolled_speakers(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn naming_a_voice_activates_the_sample_that_was_kept() {
        let pool = test_pool().await;
        voice_fixture(&pool).await;
        persist_cluster_embedding_sample(&pool, "mv", "sp-new", Some(&vec![0.5f32, 0.25, 0.125]), false).await;
        assert!(SpeakersRepository::get_enrolled_speakers(&pool).await.unwrap().is_empty());

        assert!(voiceprint::activate_stored_sample(&pool, "sp-new", "mv").await.unwrap());
        assert_eq!(SpeakersRepository::get_enrolled_speakers(&pool).await.unwrap().len(), 1);
        // Nothing stored for another meeting: nothing to activate.
        assert!(!voiceprint::activate_stored_sample(&pool, "sp-new", "m-other").await.unwrap());
    }
}
