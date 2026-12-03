//! Tauri commands for Skjald v2 sessions: tags, transcript corrections, and
//! sending an outcome to a destination.

use crate::database::models::{Tag, TranscriptEdit, WebhookDelivery};
use crate::database::repositories::recording_extras::{RecordingExtras, RecordingExtrasRepository};
use crate::database::repositories::tag::{TagError, TagsRepository};
use crate::database::repositories::transcript_edit::TranscriptEditsRepository;
use crate::database::repositories::webhook::WebhooksRepository;
use crate::state::AppState;
use crate::webhooks::outcome::DeviceInfo;
pub use skjald_core::timeline::{load_timeline, TimelineSession};
use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Runtime, State};

fn tag_err(e: TagError) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn api_list_tags(state: State<'_, AppState>) -> Result<Vec<Tag>, String> {
    TagsRepository::list(state.db_manager.pool())
        .await
        .map_err(|e| format!("Failed to list tags: {}", e))
}

/// Creates a tag, or returns the existing one with the same name in any casing.
#[tauri::command]
pub async fn api_create_tag(state: State<'_, AppState>, name: String) -> Result<Tag, String> {
    TagsRepository::ensure(state.db_manager.pool(), &name).await.map_err(tag_err)
}

/// Renames a tag on every meeting and rule.
#[tauri::command]
pub async fn api_rename_tag(state: State<'_, AppState>, from: String, to: String) -> Result<Tag, String> {
    TagsRepository::rename(state.db_manager.pool(), &from, &to).await.map_err(tag_err)
}

/// Deletes a tag: its meetings become untagged and its rule is removed.
#[tauri::command]
pub async fn api_delete_tag(state: State<'_, AppState>, name: String) -> Result<bool, String> {
    TagsRepository::delete(state.db_manager.pool(), &name)
        .await
        .map_err(|e| format!("Failed to delete tag: {}", e))
}

/// Tags (or with `tag: null`, untags) a meeting. Never sends anything.
#[tauri::command]
pub async fn api_set_meeting_tag(
    state: State<'_, AppState>,
    meeting_id: String,
    tag: Option<String>,
) -> Result<Option<Tag>, String> {
    TagsRepository::set_meeting_tag(state.db_manager.pool(), &meeting_id, tag.as_deref())
        .await
        .map_err(tag_err)
}

#[tauri::command]
pub async fn api_get_transcript_edits(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<Vec<TranscriptEdit>, String> {
    TranscriptEditsRepository::list_for_meeting(state.db_manager.pool(), &meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript corrections: {}", e))
}

/// Corrects one line as an overlay (the original is kept). `speaker_id`
/// overrides the speaker for this line only; "Every line from this voice"
/// is `api_rename_speaker` instead, which renames the voice everywhere.
/// Returns the stored correction, or null when the line is back to original.
///
/// `add_to_vocabulary` decides whether the corrected word goes into the vocabulary:
/// `true` adds it even if "learn corrected words" is off, `false` never does, and
/// omitting it lets that preference decide (then only a proper-noun-like word is learned,
/// as with dictation). Learning is best-effort and never fails the correction.
#[tauri::command]
pub async fn api_edit_transcript_line<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
    line_id: String,
    text: Option<String>,
    speaker_id: Option<String>,
    add_to_vocabulary: Option<bool>,
) -> Result<Option<TranscriptEdit>, String> {
    let learn = skjald_core::sessions::LearnWords::from_option(add_to_vocabulary, || {
        crate::app_preferences::load_app_preferences(&app).auto_add_to_dictionary
    });
    skjald_core::sessions::edit_transcript_line(
        state.db_manager.pool(),
        &meeting_id,
        &line_id,
        text.as_deref(),
        speaker_id.as_deref(),
        learn,
    )
    .await
}

/// Sends a meeting's outcome to one destination now ("Send to <destination>").
/// Returns the delivery after its first attempt (or once the wait runs out),
/// so the Send sheet can show done / failed with the status code and attempt.
#[tauri::command]
pub async fn api_send_outcome<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
    webhook_id: String,
) -> Result<WebhookDelivery, String> {
    let device = DeviceInfo::current(app.package_info().version.to_string());
    skjald_core::sharing::destinations::send_outcome_now(state.db_manager.pool(), &meeting_id, &webhook_id, &device).await
}

/// Every outcome delivery for a meeting, newest first -- the session's `sent` list.
#[tauri::command]
pub async fn api_list_meeting_sends(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<Vec<WebhookDelivery>, String> {
    skjald_core::sharing::destinations::list_meeting_sends(state.db_manager.pool(), &meeting_id).await
}

/// Stores what the recording screen collected (consent record, markers, gaps,
/// typed notes) once the recording has been saved as `meeting_id`.
#[tauri::command]
pub async fn api_save_recording_extras(
    state: State<'_, AppState>,
    meeting_id: String,
    extras: RecordingExtras,
) -> Result<(), String> {
    // Markers and notes journaled while recording join what the webview sent.
    let extras = crate::audio::recording_extras::take_merged(extras);
    RecordingExtrasRepository::save(state.db_manager.pool(), &meeting_id, &extras)
        .await
        .map_err(|e| format!("Failed to save the recording's notes and markers: {}", e))
}

/// Remembers which calendar event the take that just started is for (a reminder's Record, the
/// Home "Today" row), so the session is linked to it when saved. A bad id or source clears it.
#[tauri::command]
pub fn recording_set_calendar_event(id: Option<String>, source: Option<String>, attendees: Option<Vec<String>>) {
    let link = match (id, source) {
        (Some(id), Some(source)) => crate::database::repositories::recording_extras::CalendarEventLink::parse(&id, &source)
            .map(|link| link.with_attendees(&attendees.unwrap_or_default())),
        _ => None,
    };
    crate::audio::recording_extras::set_calendar_event(link);
}

#[tauri::command]
pub async fn api_get_recording_extras(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<RecordingExtras, String> {
    RecordingExtrasRepository::load(state.db_manager.pool(), &meeting_id)
        .await
        .map_err(|e| format!("Failed to load the recording's notes and markers: {}", e))
}

pub use skjald_core::outcome::outcome_input_text;

/// Writes (or rewrites) a meeting's outcome with the configured summary model,
/// in the background: Processing calls this right after a recording is saved,
/// so the outcome no longer waits for the session page to be opened. Progress
/// is the existing summary status (`api_get_summary`); completion fires the
/// tag rule and the outcome_ready notification.
#[tauri::command]
pub async fn api_write_outcome<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
    // The meeting's summary language (its override, or the detected transcript
    // language), resolved by the frontend; None lets the model follow the transcript.
    summary_language: Option<String>,
) -> Result<crate::summary::commands::ProcessTranscriptResponse, String> {
    skjald_core::outcome::write_outcome(
        crate::summary::env::outcome_env(&app),
        state.db_manager.pool().clone(),
        meeting_id,
        summary_language,
    )
    .await
}

pub use skjald_core::processing::ProcessingInfo;

#[tauri::command]
pub async fn api_get_processing_info(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<ProcessingInfo, String> {
    skjald_core::processing::get_processing_info(state.db_manager.pool(), &meeting_id).await
}

// Moved to `skjald-core` (the SwiftUI app reads the same session); re-exported so paths are unchanged.
pub use skjald_core::sessions::{
    is_placeholder_name, voices, OutcomeItem, SessionLine, SessionOutcome, SessionSpeaker, SessionTarget, SessionView, Voice,
};

#[tauri::command]
pub async fn api_get_session<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<SessionView, String> {
    let mut view = skjald_core::sessions::get_session(state.db_manager.pool(), &meeting_id).await?;
    // The recording, allowed for playback for this one file only.
    if let Some(path) = view.audio_path.clone() {
        use tauri::Manager;
        if let Err(e) = app.asset_protocol_scope().allow_file(&path) {
            log::warn!("Could not allow the recording for playback: {}", e);
            view.audio_path = None;
            view.audio_bytes = None;
        }
    }
    Ok(view)
}

/// "Add a note" on a saved session.
#[tauri::command]
pub async fn api_add_session_note(
    state: State<'_, AppState>,
    meeting_id: String,
    text: String,
) -> Result<crate::database::repositories::recording_extras::TypedNote, String> {
    skjald_core::sessions::add_session_note(state.db_manager.pool(), &meeting_id, &text).await
}

/// Voices in one session, most talk first (Speakers from the transcript).
#[tauri::command]
pub async fn api_get_session_voices(state: State<'_, AppState>, meeting_id: String) -> Result<Vec<Voice>, String> {
    skjald_core::sessions::session_voices(state.db_manager.pool(), &meeting_id).await
}

/// Every voice across sessions (Settings › Speakers, bulk naming).
#[tauri::command]
pub async fn api_list_voices(state: State<'_, AppState>) -> Result<Vec<Voice>, String> {
    skjald_core::sessions::all_voices(state.db_manager.pool()).await
}

/// Names a voice everywhere it appears. An empty name clears it back to a
/// placeholder ("Speaker 3").
#[tauri::command]
pub async fn api_name_voice<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
    speaker_id: String,
    name: String,
) -> Result<String, String> {
    let named = skjald_core::sessions::name_voice(state.db_manager.pool(), &speaker_id, &name).await?;
    // A named voice keeps a voice print, so later meetings recognise the person. Naming only renamed
    // before, which left every named voice without one. A cleared name (a placeholder) has nothing to keep.
    if !skjald_core::sessions::is_placeholder_name(&named) {
        enroll_named_voice_in_background(app, state.db_manager.pool().clone(), speaker_id);
    }
    Ok(named)
}

/// The full name on this computer's account ("Sebastian Krumhausen"), offered as the person's own name
/// the first time they say a voice is theirs. None when it cannot be read.
#[tauri::command]
pub fn api_system_user_name() -> Option<String> {
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("id")
        .arg("-F")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    #[cfg(all(not(target_os = "macos"), not(target_os = "ios")))]
    let name = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).ok();
    #[cfg(target_os = "ios")]
    let name: Option<String> = None;
    name.filter(|n| !n.is_empty())
}

/// "This is a person I have already saved": moves every line of `speaker_id` in this meeting to the saved
/// voice `known_speaker_id`, so there is one person and not a second voice with the same name, then
/// adds this meeting's sample to that person's voice print in the background.
#[tauri::command]
pub async fn api_assign_known_voice<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
    speaker_id: String,
    known_speaker_id: String,
) -> Result<(), String> {
    skjald_core::sessions::assign_to_known_voice(state.db_manager.pool(), &meeting_id, &speaker_id, &known_speaker_id).await?;
    tauri::async_runtime::spawn(async move {
        if let Err(e) = crate::audio::voiceprint::enroll_speaker(app, meeting_id.clone(), known_speaker_id.clone()).await {
            log::warn!("Voice enrolment for {known_speaker_id} in {meeting_id} failed: {e}");
        }
    });
    Ok(())
}

/// "This voice is me": every line of `speaker_id` in this meeting goes to the owner's "Me", and the voice's sample teaches
/// the owner's voice print.
#[tauri::command]
pub async fn api_claim_voice_as_me(state: State<'_, AppState>, meeting_id: String, speaker_id: String) -> Result<(), String> {
    skjald_core::sessions::claim_voice_as_me(state.db_manager.pool(), &meeting_id, &speaker_id).await.map(|_| ())
}

/// Whether any line of this meeting is the owner's own "Me".
#[tauri::command]
pub async fn api_meeting_has_me(state: State<'_, AppState>, meeting_id: String) -> Result<bool, String> {
    skjald_core::sessions::meeting_has_me(state.db_manager.pool(), &meeting_id).await
}

/// Enrols `speaker_id` from the three most recent sessions it speaks in (the rename must not wait for
/// audio to be decoded). Failures are logged: the name is already saved.
fn enroll_named_voice_in_background<R: tauri::Runtime>(app: tauri::AppHandle<R>, pool: sqlx::SqlitePool, speaker_id: String) {
    tauri::async_runtime::spawn(async move {
        let meetings: Vec<(String,)> = sqlx::query_as(
            "SELECT t.meeting_id FROM transcripts t JOIN meetings m ON m.id = t.meeting_id
              WHERE t.speaker_id = ? GROUP BY t.meeting_id ORDER BY m.created_at DESC LIMIT 3",
        )
        .bind(&speaker_id)
        .fetch_all(&pool)
        .await
        .unwrap_or_default();
        for (meeting_id,) in meetings {
            if let Err(e) = crate::audio::voiceprint::enroll_speaker(app.clone(), meeting_id.clone(), speaker_id.clone()).await {
                log::warn!("Voice enrolment for {speaker_id} in {meeting_id} failed: {e}");
            }
        }
    });
}

pub use skjald_core::home::{search_moments, Moment};

#[tauri::command]
pub async fn api_search_moments(
    state: State<'_, AppState>,
    query: String,
    speaker: Option<String>,
    tag: Option<String>,
    from: Option<String>,
    to: Option<String>,
) -> Result<Vec<Moment>, String> {
    search_moments(
        state.db_manager.pool(),
        &query,
        speaker.as_deref(),
        tag.as_deref(),
        from.as_deref(),
        to.as_deref(),
        100,
    )
    .await
    .map_err(|e| format!("Search failed: {}", e))
}

/// Every recorded session, newest first, with what the Home row shows.
#[tauri::command]
pub async fn api_get_timeline(state: State<'_, AppState>) -> Result<Vec<TimelineSession>, String> {
    load_timeline(state.db_manager.pool())
        .await
        .map_err(|e| format!("Failed to load sessions: {}", e))
}

/// Records that the user opened a session (clears its "New" status). Only
/// the first open is kept.
#[tauri::command]
pub async fn api_mark_meeting_opened(state: State<'_, AppState>, meeting_id: String) -> Result<(), String> {
    skjald_core::sessions::mark_meeting_opened(state.db_manager.pool(), &meeting_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
    use crate::test_support::test_pool;
    use skjald_core::sessions::learn_from_line_edit;
    use chrono::Utc;

    async fn meeting(pool: &SqlitePool, id: &str, started: &str, ended: Option<&str>) {
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, started_at, ended_at) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(format!("Meeting {id}"))
        .bind(Utc::now())
        .bind(Utc::now())
        .bind(started)
        .bind(ended)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn summary(pool: &SqlitePool, id: &str, status: &str) {
        sqlx::query("INSERT INTO summary_processes (meeting_id, status, created_at, updated_at) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(status)
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn newest_first_with_duration_and_status_words() {
        let pool = test_pool().await;
        meeting(&pool, "old", "2026-07-17T14:00:00+00:00", Some("2026-07-17T14:44:00+00:00")).await;
        meeting(&pool, "new", "2026-07-28T14:02:00+00:00", Some("2026-07-28T14:50:00+00:00")).await;
        meeting(&pool, "writing", "2026-07-28T09:30:00+00:00", None).await;
        meeting(&pool, "failed", "2026-07-27T15:20:00+00:00", None).await;
        summary(&pool, "new", "completed").await;
        summary(&pool, "old", "completed").await;
        summary(&pool, "writing", "PENDING").await;
        summary(&pool, "failed", "failed").await;
        sqlx::query("UPDATE meetings SET opened_at = '2026-07-17T15:00:00+00:00' WHERE id = 'old'")
            .execute(&pool)
            .await
            .unwrap();

        let t = load_timeline(&pool).await.unwrap();

        let ids: Vec<&str> = t.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["new", "writing", "failed", "old"]);
        assert_eq!(t[0].duration, Some(2880.0));
        assert_eq!(t[0].status, Some("new"));
        assert_eq!(t[1].status, Some("writing"));
        assert_eq!(t[2].status, Some("partial"));
        assert_eq!(t[3].status, None);
    }

    #[tokio::test]
    async fn outcome_input_has_stamps_speakers_corrections_and_notes() {
        use crate::database::repositories::recording_extras::{RecordingExtras, TypedNote};
        let pool = test_pool().await;
        meeting(&pool, "m1", "2026-07-28T14:02:00+00:00", None).await;
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('s1', 'Mette', ?, ?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, speaker_id) VALUES
             ('l1', 'm1', 'Vi skærer.', 'x', 1.0, 's1'), ('l2', 'm1', 'Lock the scope.', 'x', 74.0, NULL)",
        )
        .execute(&pool)
        .await
        .unwrap();
        TranscriptEditsRepository::set(&pool, "m1", "l2", Some("Let's lock the scope."), None).await.unwrap();
        RecordingExtrasRepository::save(
            &pool,
            "m1",
            &RecordingExtras { notes: vec![TypedNote { t: 252.0, text: "QA week".into() }], ..Default::default() },
        )
        .await
        .unwrap();

        assert_eq!(
            outcome_input_text(&pool, "m1").await.unwrap(),
            "[00:01] Mette: Vi skærer.\n[01:14] Let's lock the scope.\n\nNotes typed during the meeting:\n[04:12] QA week"
        );
    }

    #[tokio::test]
    async fn an_imported_file_reads_imported_until_sent() {
        let pool = test_pool().await;
        meeting(&pool, "i1", "2026-07-28T14:02:00+00:00", None).await;
        sqlx::query("UPDATE meetings SET source = 'import' WHERE id = 'i1'").execute(&pool).await.unwrap();
        summary(&pool, "i1", "completed").await;
        assert_eq!(load_timeline(&pool).await.unwrap()[0].status, Some("imported"));
    }

    #[tokio::test]
    async fn a_watch_recording_reads_watch_until_sent() {
        let pool = test_pool().await;
        meeting(&pool, "w1", "2026-07-28T14:02:00+00:00", None).await;
        sqlx::query("UPDATE meetings SET source = 'watch' WHERE id = 'w1'").execute(&pool).await.unwrap();
        summary(&pool, "w1", "completed").await;
        assert_eq!(load_timeline(&pool).await.unwrap()[0].status, Some("watch"));
    }

    async fn line_with_uncertain_word(pool: &SqlitePool) {
        meeting(pool, "m1", "2026-07-28T14:02:00+00:00", None).await;
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, confidence, uncertain_word, uncertain_start, uncertain_end)
             VALUES ('l1', 'm1', 'We signed with Bergmann today.', 'x', 1.0, 0.41, 'Bergmann', 15, 23)",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_correction_the_user_asked_to_learn_reaches_the_vocabulary() {
        use crate::database::repositories::dictionary::DictionaryRepository;
        let pool = test_pool().await;
        line_with_uncertain_word(&pool).await;
        learn_from_line_edit(&pool, "m1", "l1", "We signed with Bergman & Co today.", true).await;
        let terms = DictionaryRepository::list_all(&pool).await.unwrap();
        assert_eq!(terms.len(), 1);
        assert_eq!(terms[0].term, "Bergman & Co");
        assert_eq!(terms[0].misheard.as_deref(), Some("Bergmann"));
    }

    #[tokio::test]
    async fn learning_on_its_own_only_takes_proper_noun_like_words() {
        use crate::database::repositories::dictionary::DictionaryRepository;
        let pool = test_pool().await;
        line_with_uncertain_word(&pool).await;
        // Lowercase word swap: not learned automatically.
        learn_from_line_edit(&pool, "m1", "l1", "We signed with Bergmann tomorrow.", false).await;
        assert!(DictionaryRepository::list_all(&pool).await.unwrap().is_empty());
        // The same swap when the user asked for it: learned.
        learn_from_line_edit(&pool, "m1", "l1", "We signed with Bergmann tomorrow.", true).await;
        assert_eq!(DictionaryRepository::list_all(&pool).await.unwrap()[0].term, "tomorrow");
        // A proper noun is learned automatically.
        learn_from_line_edit(&pool, "m1", "l1", "We signed with Bergman today.", false).await;
        assert!(DictionaryRepository::list_all(&pool).await.unwrap().iter().any(|t| t.term == "Bergman"));
    }

    #[tokio::test]
    async fn a_line_that_is_gone_teaches_nothing() {
        use crate::database::repositories::dictionary::DictionaryRepository;
        let pool = test_pool().await;
        line_with_uncertain_word(&pool).await;
        learn_from_line_edit(&pool, "m1", "missing", "Anything Else", true).await;
        learn_from_line_edit(&pool, "other", "l1", "Anything Else", true).await;
        assert!(DictionaryRepository::list_all(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_corrected_line_is_not_low_confidence_but_keeps_its_score() {
        use crate::database::repositories::transcript_confidence::{for_meeting, line_view};
        let pool = test_pool().await;
        line_with_uncertain_word(&pool).await;
        let lines = crate::database::repositories::meeting::MeetingsRepository::get_all_meeting_transcripts(&pool, "m1")
            .await
            .unwrap();
        let scores = for_meeting(&pool, "m1").await.unwrap();

        let before = crate::database::repositories::transcript_edit::apply_edits(&lines, &[]);
        let view = line_view(scores.get("l1"), &lines[0].transcript, &before[0].text, before[0].edited);
        assert!(view.low_confidence);
        assert_eq!(view.uncertain_word.as_deref(), Some("Bergmann"));

        TranscriptEditsRepository::set(&pool, "m1", "l1", Some("We signed with Bergman & Co today."), None)
            .await
            .unwrap();
        let edits = TranscriptEditsRepository::list_for_meeting(&pool, "m1").await.unwrap();
        let after = crate::database::repositories::transcript_edit::apply_edits(&lines, &edits);
        let view = line_view(scores.get("l1"), &lines[0].transcript, &after[0].text, after[0].edited);
        assert!(after[0].edited);
        assert!(!view.low_confidence);
        assert_eq!(view.confidence, Some(0.41));
    }

    #[test]
    fn placeholder_names() {
        assert!(is_placeholder_name("Speaker 2"));
        assert!(is_placeholder_name("Speaker A"));
        assert!(!is_placeholder_name("Mette"));
        assert!(!is_placeholder_name("Speaker"));
        assert!(!is_placeholder_name("Speaker Anders"));
    }

    #[tokio::test]
    async fn voices_are_ranked_by_talk_time_per_session_and_overall() {
        let pool = test_pool().await;
        meeting(&pool, "m1", "2026-07-28T14:02:00+00:00", None).await;
        meeting(&pool, "m2", "2026-07-29T14:02:00+00:00", None).await;
        for (id, name) in [("s1", "Mette"), ("s2", "Speaker 2")] {
            sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES (?, ?, ?, ?)")
                .bind(id).bind(name).bind(Utc::now()).bind(Utc::now())
                .execute(&pool).await.unwrap();
        }
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, speaker_id) VALUES
             ('a', 'm1', 'x', 't', 0, 30, 's1'), ('b', 'm1', 'y', 't', 30, 40, 's2'), ('c', 'm2', 'z', 't', 0, 5, 's2')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let v = voices(&pool, Some("m1")).await.unwrap();
        assert_eq!(v[0].name, "Mette");
        assert!(v[0].named);
        assert!((v[0].share - 0.75).abs() < 1e-9);
        assert!(!v[1].named);

        let all = voices(&pool, None).await.unwrap();
        let s2 = all.iter().find(|x| x.id == "s2").unwrap();
        assert_eq!((s2.lines, s2.sessions), (2, 2));
    }

    #[tokio::test]
    async fn a_delivered_outcome_reads_sent() {
        let pool = test_pool().await;
        meeting(&pool, "m1", "2026-07-28T14:02:00+00:00", None).await;
        summary(&pool, "m1", "completed").await;
        let hook = WebhooksRepository::create_destination(&pool, "Maskin", "https://x.test/h", None, false, true)
            .await
            .unwrap();
        let d = WebhookDeliveriesRepository::create_pending_for_meeting(&pool, &hook.id, "outcome.created", "{}", "metadata_only", Some("m1"))
            .await
            .unwrap();
        WebhookDeliveriesRepository::record_attempt(&pool, &d.id, "success", 1, None, None, Some(200), None)
            .await
            .unwrap();

        assert_eq!(load_timeline(&pool).await.unwrap()[0].status, Some("sent"));
    }
}
