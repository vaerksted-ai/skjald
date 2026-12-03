//! What the Session screen can do: correct a line, name and rename voices, add a note, retitle,
//! delete, mark opened. Each function does the database work and the best-effort file upkeep
//! (`meeting.md`, `metadata.json`) and nothing host-specific, so Tauri and Swift share it.

use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::recording_extras::{RecordingExtrasRepository, TypedNote};
use crate::database::repositories::speaker::{SpeakersRepository, ME_SPEAKER_ID};
use crate::database::models::TranscriptEdit;
use crate::database::repositories::transcript_edit::TranscriptEditsRepository;
use crate::meeting_markdown;
use serde::Serialize;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};

/// A voice, as the Speakers screen lists it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// False while the name is still diarization's placeholder ("Speaker 2").
    pub named: bool,
    pub lines: i64,
    /// Share of the session's talk time (0..1); across all sessions for the
    /// Settings list.
    pub share: f64,
    /// Sessions the voice appears in (Settings list; 1 for a single session).
    pub sessions: i64,
}

pub async fn voices(pool: &SqlitePool, meeting_id: Option<&str>) -> Result<Vec<Voice>, sqlx::Error> {
    let rows: Vec<(String, String, i64, f64, i64)> = sqlx::query_as(
        "SELECT s.id, s.display_name, COUNT(t.id),
                COALESCE(SUM(COALESCE(t.audio_end_time - t.audio_start_time, t.duration, 0)), 0),
                COUNT(DISTINCT t.meeting_id)
         FROM speakers s JOIN transcripts t ON t.speaker_id = s.id
         WHERE s.id != 'speaker-me' AND (?1 IS NULL OR t.meeting_id = ?1)
         GROUP BY s.id ORDER BY 4 DESC",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await?;
    let total: f64 = rows.iter().map(|r| r.3.max(0.0)).sum();
    Ok(rows
        .into_iter()
        .map(|(id, name, lines, talk, sessions)| Voice {
            named: !super::is_placeholder_name(&name),
            id,
            name,
            lines,
            share: if total > 0.0 { talk.max(0.0) / total } else { 0.0 },
            sessions,
        })
        .collect())
}

/// Voices in one session, most talk first (Speakers from the transcript).
pub async fn session_voices(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<Voice>, String> {
    voices(pool, Some(meeting_id)).await.map_err(|e| format!("Failed to load speakers: {}", e))
}

/// Every voice across sessions (Settings > Speakers, bulk naming).
pub async fn all_voices(pool: &SqlitePool) -> Result<Vec<Voice>, String> {
    voices(pool, None).await.map_err(|e| format!("Failed to load speakers: {}", e))
}

/// Names a voice everywhere it appears. An empty name clears it back to a
/// placeholder ("Speaker 3").
pub async fn name_voice(pool: &SqlitePool, speaker_id: &str, name: &str) -> Result<String, String> {
    if speaker_id == ME_SPEAKER_ID {
        return Err("The \"Me\" voice keeps its name".to_string());
    }
    let name = match name.trim() {
        "" => {
            let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speakers WHERE id != 'speaker-me'")
                .fetch_one(pool)
                .await
                .map_err(|e| e.to_string())?;
            format!("Speaker {}", n)
        }
        name => name.to_string(),
    };
    SpeakersRepository::rename_speaker(pool, speaker_id, &name)
        .await
        .map_err(|e| format!("Failed to name the speaker: {}", e))?;
    // Giving two voices of one recording the same name says they are one person.
    if !name.starts_with("Speaker ") {
        SpeakersRepository::merge_same_named_in_shared_meetings(pool, speaker_id, &name)
            .await
            .map_err(|e| format!("Failed to merge the speakers: {}", e))?;
    }
    Ok(name)
}

#[derive(Debug, Serialize)]
pub struct SpeakerRenameResult {
    pub speaker_id: String,
    pub display_name: String,
    pub merged: bool,
}

/// The result of a rename, and whether the host should enrol the voice (a rename of a real
/// speaker is an explicit enrolment; a merge is not). Enrolment needs the diarization models, so
/// it stays with the host.
pub struct RenameOutcome {
    pub result: SpeakerRenameResult,
    pub enroll: bool,
}

/// Renames a diarized speaker; the new display name applies to every transcript row referencing
/// that speaker_id. If the new name matches another speaker already used in this meeting, this is a
/// merge instead: every segment moves to that existing speaker_id.
pub async fn rename_speaker(
    pool: &SqlitePool,
    meeting_id: &str,
    speaker_id: &str,
    display_name: &str,
) -> Result<RenameOutcome, String> {
    if speaker_id == ME_SPEAKER_ID {
        return Err("The \"Me\" speaker cannot be renamed".to_string());
    }
    let trimmed = display_name.trim();

    let meeting_speakers = SpeakersRepository::get_speakers_for_meeting(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load meeting speakers: {}", e))?;

    let merge_target = meeting_speakers.into_iter().find(|s| {
        s.id != speaker_id && s.id != ME_SPEAKER_ID && s.display_name.trim().eq_ignore_ascii_case(trimmed)
    });

    if let Some(target) = merge_target {
        SpeakersRepository::reassign_all_meeting_transcripts(pool, meeting_id, speaker_id, &target.id)
            .await
            .map_err(|e| format!("Failed to merge speakers: {}", e))?;
        meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
        return Ok(RenameOutcome {
            result: SpeakerRenameResult { speaker_id: target.id, display_name: target.display_name, merged: true },
            enroll: false,
        });
    }

    let renamed = SpeakersRepository::rename_speaker(pool, speaker_id, trimmed)
        .await
        .map_err(|e| format!("Failed to rename speaker: {}", e))?;

    Ok(RenameOutcome {
        result: SpeakerRenameResult {
            speaker_id: speaker_id.to_string(),
            display_name: trimmed.to_string(),
            merged: false,
        },
        enroll: renamed,
    })
}

/// "This is a person I have already saved": moves every line of `speaker_id` in this meeting to the saved voice
/// `known_speaker_id`, so the meeting's voice is that person and not a second voice with the same name. The host then enrols
/// this meeting's sample under the saved person (`RenameOutcome::enroll`), so their voice print learns from it and the next meeting
/// is more likely to recognise them. Typing the name of a person you already saved would have made a separate voice.
pub async fn assign_to_known_voice(
    pool: &SqlitePool,
    meeting_id: &str,
    speaker_id: &str,
    known_speaker_id: &str,
) -> Result<SpeakerRenameResult, String> {
    if speaker_id == ME_SPEAKER_ID || known_speaker_id == ME_SPEAKER_ID {
        return Err("The \"Me\" voice keeps its own name".to_string());
    }
    if speaker_id == known_speaker_id {
        return Err("That is already this voice".to_string());
    }
    let known: Option<(String,)> = sqlx::query_as("SELECT display_name FROM speakers WHERE id = ?")
        .bind(known_speaker_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("Failed to load the saved voice: {}", e))?;
    let Some((known_name,)) = known else {
        return Err("That saved voice is not there any more".to_string());
    };
    if crate::sessions::is_placeholder_name(&known_name) {
        return Err("That voice has no name yet".to_string());
    }
    let in_meeting = SpeakersRepository::get_speakers_for_meeting(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load meeting speakers: {}", e))?;
    if !in_meeting.iter().any(|s| s.id == speaker_id) {
        return Err("That voice is not in this meeting".to_string());
    }
    SpeakersRepository::reassign_all_meeting_transcripts(pool, meeting_id, speaker_id, known_speaker_id)
        .await
        .map_err(|e| format!("Failed to assign the voice: {}", e))?;
    meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
    Ok(SpeakerRenameResult { speaker_id: known_speaker_id.to_string(), display_name: known_name, merged: true })
}

/// "This voice is me": moves every line of `speaker_id` in this meeting to the owner's own "Me" speaker, and the voice's sample
/// with them, so the owner's voice print learns from this meeting (and its language, microphone and room). Returns how many
/// lines moved. The voice's own row is left to the usual clean-up of voices nobody uses.
pub async fn claim_voice_as_me(pool: &SqlitePool, meeting_id: &str, speaker_id: &str) -> Result<u64, String> {
    if speaker_id == ME_SPEAKER_ID {
        return Err("That is already you".to_string());
    }
    let in_meeting = SpeakersRepository::get_speakers_for_meeting(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load meeting speakers: {}", e))?;
    if !in_meeting.iter().any(|s| s.id == speaker_id) {
        return Err("That voice is not in this meeting".to_string());
    }
    let moved = SpeakersRepository::reassign_all_meeting_transcripts(pool, meeting_id, speaker_id, ME_SPEAKER_ID)
        .await
        .map_err(|e| format!("Failed to assign the voice: {}", e))?;
    // The sample taken from this voice in this meeting becomes one of the owner's (one per speaker and meeting: an
    // existing one stays). Skipped when the owner has turned voice prints off.
    let moved_sample = sqlx::query("UPDATE OR IGNORE speaker_embeddings SET speaker_id = ? WHERE speaker_id = ? AND meeting_id = ?")
        .bind(ME_SPEAKER_ID)
        .bind(speaker_id)
        .bind(meeting_id)
        .execute(pool)
        .await
        .map_err(|e| format!("Failed to keep the voice sample: {}", e))?
        .rows_affected();
    if moved_sample > 0 {
        SpeakersRepository::recompute_centroid(pool, ME_SPEAKER_ID)
            .await
            .map_err(|e| format!("Failed to update your voice print: {}", e))?;
    }
    meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
    Ok(moved)
}

/// Whether any line of this meeting is the owner's own ("Me"): by channel on a call, or by the voice print.
pub async fn meeting_has_me(pool: &SqlitePool, meeting_id: &str) -> Result<bool, String> {
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ? AND speaker_id = ?")
        .bind(meeting_id)
        .bind(ME_SPEAKER_ID)
        .fetch_one(pool)
        .await
        .map_err(|e| format!("Failed to read the meeting: {}", e))?;
    Ok(n > 0)
}

/// Whether a corrected word goes into the vocabulary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LearnWords {
    /// Add any changed word, even if "learn corrected words" is off.
    Always,
    /// Never.
    Never,
    /// Let the preference decide (`true` = on); then only a proper-noun-like word is learned.
    Preference(bool),
}

impl LearnWords {
    /// `add_to_vocabulary` as the command takes it (omitted lets the preference decide).
    pub fn from_option(add_to_vocabulary: Option<bool>, preference: impl FnOnce() -> bool) -> Self {
        match add_to_vocabulary {
            Some(true) => LearnWords::Always,
            Some(false) => LearnWords::Never,
            None => LearnWords::Preference(preference()),
        }
    }
}

/// Reads "learn corrected words" from the preferences file the Tauri store writes
/// (`<data dir>/app_preferences.json`, key `preferences`). On when absent, as in the app.
pub fn auto_add_to_dictionary_preference(data_dir: &Path) -> bool {
    std::fs::read_to_string(data_dir.join("app_preferences.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| v.get("preferences")?.get("auto_add_to_dictionary")?.as_bool())
        .unwrap_or(true)
}

/// Corrects one line as an overlay (the original is kept). `speaker_id` overrides the speaker for
/// this line only; "Every line from this voice" is `rename_speaker` instead. Returns the stored
/// correction, or `None` when the line is back to original. Learning the corrected word is
/// best-effort and never fails the correction.
pub async fn edit_transcript_line(
    pool: &SqlitePool,
    meeting_id: &str,
    line_id: &str,
    text: Option<&str>,
    speaker_id: Option<&str>,
    learn: LearnWords,
) -> Result<Option<TranscriptEdit>, String> {
    let edit = TranscriptEditsRepository::set(pool, meeting_id, line_id, text, speaker_id)
        .await
        .map_err(|e| format!("Failed to save the correction: {}", e))?;

    if let Some(corrected) = edit.as_ref().and_then(|e| e.text.as_deref()) {
        match learn {
            LearnWords::Never | LearnWords::Preference(false) => {}
            LearnWords::Always => learn_from_line_edit(pool, meeting_id, line_id, corrected, true).await,
            LearnWords::Preference(true) => learn_from_line_edit(pool, meeting_id, line_id, corrected, false).await,
        }
    }

    meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
    Ok(edit)
}

/// Puts what a correction changed into the vocabulary. `explicit`: the user asked for it
/// (any changed word), otherwise only proper-noun-like words. Best-effort.
pub async fn learn_from_line_edit(pool: &SqlitePool, meeting_id: &str, line_id: &str, corrected: &str, explicit: bool) {
    let original: Result<Option<(String,)>, _> =
        sqlx::query_as("SELECT transcript FROM transcripts WHERE id = ? AND meeting_id = ?")
            .bind(line_id)
            .bind(meeting_id)
            .fetch_optional(pool)
            .await;
    let Ok(Some((original,))) = original else { return };
    for c in crate::dictionary::correction::line_edit_corrections(&original, corrected, !explicit) {
        crate::dictionary::contribute_correction(pool, &c.misheard, &c.corrected, "correction").await;
    }
}

/// "Add a note" on a saved session.
pub async fn add_session_note(pool: &SqlitePool, meeting_id: &str, text: &str) -> Result<TypedNote, String> {
    if text.trim().is_empty() {
        return Err("The note is empty".to_string());
    }
    RecordingExtrasRepository::add_note(pool, meeting_id, text)
        .await
        .map_err(|e| format!("Failed to save the note: {}", e))
}

/// Renames a session. A meeting needs a title.
pub async fn save_meeting_title(pool: &SqlitePool, meeting_id: &str, title: &str) -> Result<(), String> {
    let title = title.trim().to_string();
    if title.is_empty() {
        return Err("A meeting needs a title".to_string());
    }
    match MeetingsRepository::update_meeting_title(pool, meeting_id, &title).await {
        Ok(true) => {
            meeting_markdown::sync_metadata_title(pool, meeting_id, &title).await;
            meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
            Ok(())
        }
        Ok(false) => Err(format!("No meeting found with id {}", meeting_id)),
        Err(e) => Err(format!("Failed to update meeting: {}", e)),
    }
}

/// True for a folder strictly inside one of `roots` (never a root itself). A path read from the
/// database is only ever deleted from if this holds.
pub fn inside_roots(folder: &Path, roots: &[PathBuf]) -> bool {
    let Ok(folder) = folder.canonicalize() else {
        return false;
    };
    roots
        .iter()
        .filter_map(|r| r.canonicalize().ok())
        .any(|root| folder != root && folder.starts_with(&root))
}

/// Removes a deleted meeting's folder, but only one that lives inside a recordings folder
/// Skjald manages -- never an arbitrary path that happens to be stored on the row.
pub fn remove_meeting_folder(folder: &Path, roots: &[PathBuf]) {
    if !folder.exists() {
        return; // already gone
    }
    if !inside_roots(folder, roots) {
        log::warn!("Not removing meeting folder outside the recordings folder: {:?}", folder);
        return;
    }
    if let Err(e) = std::fs::remove_dir_all(folder) {
        log::error!("Failed to remove meeting folder {:?}: {}", folder, e);
    }
}

/// Deletes a session and its folder (recording, transcript files). Delete promises "Recording,
/// transcript, outcome and notes are removed from this phone". `roots` are the recordings folders
/// the folder may be removed from.
pub async fn delete_meeting(pool: &SqlitePool, meeting_id: &str, roots: &[PathBuf]) -> Result<(), String> {
    let folder_path = MeetingsRepository::get_meeting_metadata(pool, meeting_id)
        .await
        .ok()
        .flatten()
        .and_then(|m| m.folder_path);

    match MeetingsRepository::delete_meeting(pool, meeting_id).await {
        Ok(true) => {
            if let Some(folder) = folder_path {
                remove_meeting_folder(Path::new(&folder), roots);
            }
            Ok(())
        }
        Ok(false) => Err(format!("Meeting not found or could not be deleted: {}", meeting_id)),
        Err(e) => Err(format!("Failed to delete meeting: {}", e)),
    }
}

/// Records that the user opened a session (clears its "New" status). Only the first open is kept.
pub async fn mark_meeting_opened(pool: &SqlitePool, meeting_id: &str) -> Result<(), String> {
    sqlx::query("UPDATE meetings SET opened_at = ? WHERE id = ? AND opened_at IS NULL")
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(meeting_id)
        .execute(pool)
        .await
        .map_err(|e| format!("Failed to mark the session opened: {}", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use chrono::Utc;

    async fn seed(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, started_at) VALUES ('m1','Weekly',?,?,?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .bind(Utc::now().to_rfc3339())
            .execute(pool)
            .await
            .unwrap();
        // `speaker-me` is seeded by the migrations.
        for (id, name) in [("sp1", "Speaker 1"), ("sp2", "Speaker 2")] {
            sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES (?, ?, ?, ?)")
                .bind(id)
                .bind(name)
                .bind(Utc::now())
                .bind(Utc::now())
                .execute(pool)
                .await
                .unwrap();
        }
        for (i, (spk, text)) in [("sp1", "Hello there"), ("sp2", "Hi Bergman"), ("sp1", "Let us start")].iter().enumerate() {
            sqlx::query(
                "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, speaker_id, audio_start_time, audio_end_time)
                 VALUES (?, 'm1', ?, ?, ?, ?, ?)",
            )
            .bind(format!("l{i}"))
            .bind(text)
            .bind(Utc::now().to_rfc3339())
            .bind(spk)
            .bind(i as f64 * 5.0)
            .bind(i as f64 * 5.0 + 4.0)
            .execute(pool)
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn get_session_resolves_names_corrections_and_outcome() {
        let pool = test_pool().await;
        seed(&pool).await;
        name_voice(&pool, "sp1", "Mette").await.unwrap();
        edit_transcript_line(&pool, "m1", "l1", Some("Hi Bergmann"), None, LearnWords::Never).await.unwrap();
        let view = crate::sessions::get_session(&pool, "m1").await.unwrap();
        assert_eq!(view.title, "Weekly");
        assert_eq!(view.lines.len(), 3);
        assert_eq!(view.lines[0].speaker_name.as_deref(), Some("Mette"));
        assert_eq!(view.lines[1].text, "Hi Bergmann");
        assert!(view.lines[1].edited);
        assert_eq!(view.speakers.len(), 2);
        assert_eq!(view.outcome.status, "none");
    }

    #[tokio::test]
    async fn renaming_to_an_existing_name_merges() {
        let pool = test_pool().await;
        seed(&pool).await;
        name_voice(&pool, "sp1", "Mette").await.unwrap();
        let out = rename_speaker(&pool, "m1", "sp2", "mette").await.unwrap();
        assert!(out.result.merged && !out.enroll);
        assert_eq!(out.result.speaker_id, "sp1");
        let voices = session_voices(&pool, "m1").await.unwrap();
        assert_eq!(voices.len(), 1);
        assert_eq!(voices[0].lines, 3);
    }

    /// A second meeting with one voice, and a saved person ("Mette") from an earlier one.
    async fn seed_saved_person(pool: &SqlitePool) {
        seed(pool).await;
        name_voice(pool, "sp1", "Mette").await.unwrap(); // the saved person: named in m1
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, started_at) VALUES ('m2','Later',?,?,?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .bind(Utc::now().to_rfc3339())
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('sp9', 'Speaker 9', ?, ?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(pool)
            .await
            .unwrap();
        for (i, text) in ["Good morning", "Shall we begin"].iter().enumerate() {
            sqlx::query(
                "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, speaker_id, audio_start_time, audio_end_time)
                 VALUES (?, 'm2', ?, ?, 'sp9', ?, ?)",
            )
            .bind(format!("n{i}"))
            .bind(text)
            .bind(Utc::now().to_rfc3339())
            .bind(i as f64 * 5.0)
            .bind(i as f64 * 5.0 + 4.0)
            .execute(pool)
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn a_voice_can_be_assigned_to_a_person_already_saved() {
        let pool = test_pool().await;
        seed_saved_person(&pool).await;
        let out = assign_to_known_voice(&pool, "m2", "sp9", "sp1").await.unwrap();
        assert!(out.merged);
        assert_eq!(out.speaker_id, "sp1");
        assert_eq!(out.display_name, "Mette");
        // The meeting's lines now belong to the saved person, under her name: one voice, not a second "Mette".
        let voices = session_voices(&pool, "m2").await.unwrap();
        assert_eq!(voices.len(), 1);
        assert_eq!(voices[0].id, "sp1");
        assert_eq!(voices[0].name, "Mette");
        assert_eq!(voices[0].lines, 2);
        // The earlier meeting is untouched.
        assert_eq!(session_voices(&pool, "m1").await.unwrap().iter().map(|v| v.lines).sum::<i64>(), 3);
    }

    #[tokio::test]
    async fn a_voice_can_be_claimed_as_me_and_teaches_the_print() {
        let pool = test_pool().await;
        seed_saved_person(&pool).await;
        sqlx::query("INSERT INTO speaker_embeddings (id, speaker_id, meeting_id, embedding, embedding_model, created_at) VALUES ('e9', 'sp9', 'm2', ?, 'nemo_en_titanet_small', ?)")
            .bind(vec![0u8; 8])
            .bind(Utc::now())
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(claim_voice_as_me(&pool, "m2", "sp9").await.unwrap(), 2);
        // "Me" is never in the voice list; its lines are in the meeting.
        assert!(session_voices(&pool, "m2").await.unwrap().is_empty());
        assert!(meeting_has_me(&pool, "m2").await.unwrap());
        let (mine,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speaker_embeddings WHERE speaker_id = 'speaker-me'").fetch_one(&pool).await.unwrap();
        let all: Vec<(String, String, Option<String>)> = sqlx::query_as("SELECT id, speaker_id, meeting_id FROM speaker_embeddings").fetch_all(&pool).await.unwrap();
        assert_eq!(mine, 1, "the sample moved to the owner: {all:?}");
        assert!(claim_voice_as_me(&pool, "m2", ME_SPEAKER_ID).await.is_err());
        assert!(claim_voice_as_me(&pool, "m1", "sp9").await.is_err(), "the voice must be in the meeting");
    }

    #[tokio::test]
    async fn assigning_refuses_what_it_should() {
        let pool = test_pool().await;
        seed_saved_person(&pool).await;
        assert!(assign_to_known_voice(&pool, "m2", ME_SPEAKER_ID, "sp1").await.is_err(), "the Me voice keeps its name");
        assert!(assign_to_known_voice(&pool, "m2", "sp9", ME_SPEAKER_ID).await.is_err(), "and cannot be the target");
        assert!(assign_to_known_voice(&pool, "m2", "sp9", "sp9").await.is_err(), "a voice is not assigned to itself");
        assert!(assign_to_known_voice(&pool, "m2", "sp9", "sp2").await.is_err(), "a voice with no name is not a saved person");
        assert!(assign_to_known_voice(&pool, "m2", "sp9", "nobody").await.is_err(), "nor is one that does not exist");
        assert!(assign_to_known_voice(&pool, "m1", "sp9", "sp1").await.is_err(), "the voice must be in the meeting");
        // Nothing moved.
        assert_eq!(session_voices(&pool, "m2").await.unwrap()[0].id, "sp9");
    }

    #[tokio::test]
    async fn rename_enrols_and_the_me_voice_is_protected() {
        let pool = test_pool().await;
        seed(&pool).await;
        let out = rename_speaker(&pool, "m1", "sp2", "Jonas").await.unwrap();
        assert!(!out.result.merged && out.enroll);
        assert!(rename_speaker(&pool, "m1", ME_SPEAKER_ID, "X").await.is_err());
        assert!(name_voice(&pool, ME_SPEAKER_ID, "X").await.is_err());
        // An empty name goes back to a placeholder.
        let name = name_voice(&pool, "sp2", "  ").await.unwrap();
        assert!(crate::sessions::is_placeholder_name(&name));
    }

    #[tokio::test]
    async fn notes_titles_and_opened() {
        let pool = test_pool().await;
        seed(&pool).await;
        assert!(add_session_note(&pool, "m1", "  ").await.is_err());
        add_session_note(&pool, "m1", "Remember the budget").await.unwrap();
        let view = crate::sessions::get_session(&pool, "m1").await.unwrap();
        assert_eq!(view.extras.notes.len(), 1);
        assert!(save_meeting_title(&pool, "m1", " ").await.is_err());
        save_meeting_title(&pool, "m1", "Q3 plan").await.unwrap();
        assert!(save_meeting_title(&pool, "nope", "x").await.is_err());
        mark_meeting_opened(&pool, "m1").await.unwrap();
        mark_meeting_opened(&pool, "m1").await.unwrap();
        assert_eq!(crate::sessions::get_session(&pool, "m1").await.unwrap().title, "Q3 plan");
    }

    #[tokio::test]
    async fn delete_removes_the_session_and_only_folders_inside_the_roots() {
        let pool = test_pool().await;
        seed(&pool).await;
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("m1");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("audio.m4a"), b"x").unwrap();
        sqlx::query("UPDATE meetings SET folder_path = ? WHERE id = 'm1'")
            .bind(folder.to_string_lossy().to_string())
            .execute(&pool)
            .await
            .unwrap();
        delete_meeting(&pool, "m1", &[root.path().to_path_buf()]).await.unwrap();
        assert!(!folder.exists());
        assert!(crate::sessions::get_session(&pool, "m1").await.is_err());
        assert!(delete_meeting(&pool, "m1", &[]).await.is_err());

        // Outside the roots the folder is left alone.
        let other = tempfile::tempdir().unwrap();
        assert!(!inside_roots(other.path(), &[root.path().to_path_buf()]));
        assert!(!inside_roots(root.path(), &[root.path().to_path_buf()]));
    }

    #[test]
    fn learn_policy_follows_the_argument_then_the_preference() {
        assert_eq!(LearnWords::from_option(Some(true), || false), LearnWords::Always);
        assert_eq!(LearnWords::from_option(Some(false), || true), LearnWords::Never);
        assert_eq!(LearnWords::from_option(None, || true), LearnWords::Preference(true));
        let dir = tempfile::tempdir().unwrap();
        assert!(auto_add_to_dictionary_preference(dir.path()));
        std::fs::write(dir.path().join("app_preferences.json"), r#"{"preferences":{"auto_add_to_dictionary":false}}"#).unwrap();
        assert!(!auto_add_to_dictionary_preference(dir.path()));
    }
}
