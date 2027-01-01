//! Session screen: Outcome / Transcript / Notes, speakers, tags, line corrections.
//!
//! Owned by the "session" feature. Thin wrappers over `skjald_core::sessions`; the records below
//! mirror the Tauri `SessionView` (camelCase there, snake_case here) so Swift sees plain structs.

use crate::{SkjaldCore, SkjaldError};
use skjald_core::database::repositories::recording_extras as extras;
use skjald_core::database::repositories::tag::TagsRepository;
use skjald_core::sessions as core;

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionOutcomeItem {
    /// A stable key derived from the item's text (the same item in a rewritten outcome keeps
    /// it). `outcome_set_tick` takes it.
    pub id: String,
    /// Seconds into the recording the item refers to, when the write-up gave one.
    pub t: Option<f64>,
    pub text: String,
    /// Who the task is for (actions only).
    pub owner: Option<String>,
    /// Ticked off (actions only).
    pub done: bool,
}

impl From<core::OutcomeItem> for SessionOutcomeItem {
    fn from(i: core::OutcomeItem) -> Self {
        SessionOutcomeItem { id: i.id, t: i.t, text: i.text, owner: i.owner, done: i.done }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionOutcome {
    /// "completed" | "pending" | "failed" | "cancelled" | "none".
    pub status: String,
    pub summary: String,
    pub decisions: Vec<SessionOutcomeItem>,
    pub actions: Vec<SessionOutcomeItem>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionLine {
    pub id: String,
    pub t: Option<f64>,
    pub end: Option<f64>,
    pub speaker_id: Option<String>,
    pub speaker_name: Option<String>,
    pub text: String,
    pub edited: bool,
    pub confidence: Option<f32>,
    pub low_confidence: bool,
    pub uncertain_word: Option<String>,
    /// Unicode scalar offsets into `text`, end exclusive.
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionSpeaker {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionTarget {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionNote {
    /// Seconds into the recording; negative (-1) for a note added afterwards.
    pub t: f64,
    pub text: String,
}

impl From<extras::TypedNote> for SessionNote {
    fn from(n: extras::TypedNote) -> Self {
        SessionNote { t: n.t, text: n.text }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionGap {
    pub t: f64,
    pub duration: f64,
    pub reason: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionConsentParticipant {
    pub name: String,
    pub agreed: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionConsent {
    pub announced_at: String,
    pub region: String,
    pub language: String,
    pub wording: String,
    pub strict: bool,
    pub participants: Vec<SessionConsentParticipant>,
    /// "Everyone agreed: ..." / "Agreed: ..." text, when participants were recorded.
    pub tally: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionCalendarEventLink {
    pub id: String,
    pub source: String,
    /// The other attendees' names (never the person).
    pub attendees: Vec<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionView {
    pub id: String,
    pub title: String,
    pub started_at: String,
    pub duration: Option<f64>,
    pub languages: Vec<String>,
    pub tag: Option<String>,
    /// "device" | "cloud", or nil when it is not known (older meetings, no outcome yet).
    pub processed_on: Option<String>,
    pub rule_destination: Option<String>,
    pub send_target: Option<SessionTarget>,
    pub outcome: SessionOutcome,
    pub notes: Vec<SessionNote>,
    /// Seconds into the recording of each marker.
    pub markers: Vec<f64>,
    pub gaps: Vec<SessionGap>,
    pub consent: Option<SessionConsent>,
    pub calendar_event: Option<SessionCalendarEventLink>,
    pub lines: Vec<SessionLine>,
    /// Words the person corrected in this meeting's transcript; 0 when none.
    pub corrected_words: u32,
    pub speakers: Vec<SessionSpeaker>,
    /// Absolute path of the recording on disk.
    pub audio_path: Option<String>,
    pub audio_bytes: Option<u64>,
    pub folder_path: Option<String>,
    pub diarization_running: bool,
    /// Professional use: the "Person or case". Nil while the switch is off.
    pub subject: Option<String>,
    /// Professional use: RFC3339 time the write-up was marked Reviewed. Nil while it is a draft or the switch is off.
    pub reviewed_at: Option<String>,
    /// Professional use: the meeting is marked sensitive. False while the switch is off.
    pub sensitive: bool,
}

impl From<core::SessionView> for SessionView {
    fn from(v: core::SessionView) -> Self {
        SessionView {
            id: v.id,
            title: v.title,
            started_at: v.started_at,
            duration: v.duration,
            languages: v.languages,
            tag: v.tag,
            processed_on: v.processed_on,
            rule_destination: v.rule_destination,
            send_target: v.send_target.map(|t| SessionTarget { id: t.id, name: t.name }),
            outcome: SessionOutcome {
                status: v.outcome.status,
                summary: v.outcome.summary,
                decisions: v.outcome.decisions.into_iter().map(Into::into).collect(),
                actions: v.outcome.actions.into_iter().map(Into::into).collect(),
                error: v.outcome.error,
            },
            notes: v.extras.notes.into_iter().map(Into::into).collect(),
            markers: v.extras.markers.into_iter().map(|m| m.t).collect(),
            gaps: v
                .extras
                .gaps
                .into_iter()
                .map(|g| SessionGap { t: g.t, duration: g.duration, reason: g.reason })
                .collect(),
            consent: v.extras.consent.map(|c| {
                let tally = c.tally();
                SessionConsent {
                    announced_at: c.announced_at,
                    region: c.region,
                    language: c.language,
                    wording: c.wording,
                    strict: c.strict,
                    participants: c
                        .participants
                        .into_iter()
                        .map(|p| SessionConsentParticipant { name: p.name, agreed: p.agreed })
                        .collect(),
                    tally,
                }
            }),
            calendar_event: v
                .calendar_event
                .map(|e| SessionCalendarEventLink { id: e.id, source: e.source, attendees: e.attendees }),
            lines: v
                .lines
                .into_iter()
                .map(|l| SessionLine {
                    id: l.id,
                    t: l.t,
                    end: l.end,
                    speaker_id: l.speaker_id,
                    speaker_name: l.speaker_name,
                    text: l.text,
                    edited: l.edited,
                    confidence: l.confidence,
                    low_confidence: l.low_confidence,
                    uncertain_word: l.uncertain_word,
                    uncertain_start: l.uncertain_start,
                    uncertain_end: l.uncertain_end,
                })
                .collect(),
            corrected_words: v.corrected_words,
            speakers: v.speakers.into_iter().map(|s| SessionSpeaker { id: s.id, name: s.name }).collect(),
            audio_path: v.audio_path,
            audio_bytes: v.audio_bytes,
            folder_path: v.folder_path,
            diarization_running: v.diarization_running,
            subject: v.subject,
            reviewed_at: v.reviewed_at,
            sensitive: v.sensitive,
        }
    }
}

/// A voice in a session (Speakers).
#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionVoice {
    pub id: String,
    pub name: String,
    /// False while the name is still diarization's placeholder ("Speaker 2").
    pub named: bool,
    pub lines: i64,
    pub share: f64,
    pub sessions: i64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionSpeakerRenameResult {
    pub speaker_id: String,
    pub display_name: String,
    /// The name matched another speaker in the meeting, so the two were merged.
    pub merged: bool,
}

/// What a correction left on a line (the original is kept underneath).
/// A voice in a meeting that sounds like a person already saved, to be confirmed by the person.
#[derive(Debug, Clone, uniffi::Record)]
pub struct VoiceSuggestionRecord {
    pub speaker_id: String,
    pub known_speaker_id: String,
    pub name: String,
    /// 0 to 1: how alike the two voices are.
    pub score: f64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionLineEdit {
    pub line_id: String,
    pub text: Option<String>,
    pub speaker_id: Option<String>,
}

/// The word the engine was unsure of and up to three words it may have meant.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionLineSuggestions {
    pub heard: Option<String>,
    pub options: Vec<String>,
}

/// A destination as the tag picker's rule sentence needs it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionTagRule {
    /// The destination's name (its URL when it has none).
    pub name: String,
    /// The tag that sends to it on its own, if any.
    pub auto_tag: Option<String>,
}

/// A tag as the picker lists it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionTag {
    pub name: String,
}

// `recordings_roots()` (the folders a deleted session's files may be removed from) is defined once,
// in settings.rs.

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Everything the Session screen shows.
    pub async fn session(&self, meeting_id: String) -> Result<SessionView, SkjaldError> {
        core::get_session(&self.pool, &meeting_id).await.map(Into::into).map_err(SkjaldError::from_display)
    }

    /// Records that the session was opened (clears its "New" status). Only the first open counts.
    pub async fn mark_meeting_opened(&self, meeting_id: String) -> Result<(), SkjaldError> {
        core::mark_meeting_opened(&self.pool, &meeting_id).await.map_err(SkjaldError::from_display)
    }

    pub async fn save_meeting_title(&self, meeting_id: String, title: String) -> Result<(), SkjaldError> {
        core::save_meeting_title(&self.pool, &meeting_id, &title).await.map_err(SkjaldError::from_display)
    }

    /// Ticks a to-do off (or clears it). `item_key` is the action's `SessionOutcomeItem.id`; the
    /// tick is stored in the core and shows up in `session`, Copy and the exports.
    pub async fn outcome_set_tick(&self, meeting_id: String, item_key: String, done: bool) -> Result<(), SkjaldError> {
        core::ticks::set_tick(&self.pool, &meeting_id, &item_key, done).await.map_err(SkjaldError::from_display)
    }

    /// Deletes the session, its recording and its files.
    pub async fn delete_meeting(&self, meeting_id: String) -> Result<(), SkjaldError> {
        let roots = self.recordings_roots();
        core::delete_meeting(&self.pool, &meeting_id, &roots).await.map_err(SkjaldError::from_display)
    }

    /// "Add a note" on a saved session.
    pub async fn add_session_note(&self, meeting_id: String, text: String) -> Result<SessionNote, SkjaldError> {
        core::add_session_note(&self.pool, &meeting_id, &text).await.map(Into::into).map_err(SkjaldError::from_display)
    }

    /// Voices in one session, most talk first.
    pub async fn session_voices(&self, meeting_id: String) -> Result<Vec<SessionVoice>, SkjaldError> {
        core::session_voices(&self.pool, &meeting_id)
            .await
            .map(|list| {
                list.into_iter()
                    .map(|v| SessionVoice { id: v.id, name: v.name, named: v.named, lines: v.lines, share: v.share, sessions: v.sessions })
                    .collect()
            })
            .map_err(SkjaldError::from_display)
    }

    /// Names a voice everywhere it appears. An empty name goes back to a placeholder. Returns the
    /// name now stored.
    pub async fn name_voice(&self, speaker_id: String, name: String) -> Result<String, SkjaldError> {
        let stored = core::name_voice(&self.pool, &speaker_id, &name).await.map_err(SkjaldError::from_display)?;
        // A real name is an explicit enrolment: remember the voice in the background (engines-onnx).
        if !core::is_placeholder_name(&stored) {
            self.engines_spawn_enroll_voice(&speaker_id);
        }
        Ok(stored)
    }

    /// Renames a speaker in one meeting. A name another speaker there already has is a merge.
    /// A rename of a real speaker also enrols the voice in the background (engines-onnx), so the
    /// name is remembered across meetings; a merge does not.
    pub async fn rename_speaker(
        &self,
        meeting_id: String,
        speaker_id: String,
        display_name: String,
    ) -> Result<SessionSpeakerRenameResult, SkjaldError> {
        let outcome = core::rename_speaker(&self.pool, &meeting_id, &speaker_id, &display_name)
            .await
            .map_err(SkjaldError::from_display)?;
        if outcome.enroll {
            self.engines_spawn_enroll(&meeting_id, &speaker_id);
        }
        Ok(SessionSpeakerRenameResult {
            speaker_id: outcome.result.speaker_id,
            display_name: outcome.result.display_name,
            merged: outcome.result.merged,
        })
    }

    /// The voices in this meeting that still have no name and sound like a saved person (not close enough to be named
    /// without asking). Ask "Is this {name}?"; yes is `assign_to_known_voice`.
    pub async fn voice_suggestions(&self, meeting_id: String) -> Vec<VoiceSuggestionRecord> {
        skjald_core::engines::voiceprint::suggest_voices(&self.pool, &meeting_id)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|s| VoiceSuggestionRecord {
                speaker_id: s.speaker_id,
                known_speaker_id: s.known_speaker_id,
                name: s.name,
                score: s.score as f64,
            })
            .collect()
    }

    /// "This is a person I have already saved": this meeting's voice becomes the saved voice `known_speaker_id` (every line
    /// moves over; a second voice with the same name is not made), and the voice is enrolled in the background under the saved
    /// person, so their voice print learns from this meeting.
    pub async fn assign_to_known_voice(
        &self,
        meeting_id: String,
        speaker_id: String,
        known_speaker_id: String,
    ) -> Result<SessionSpeakerRenameResult, SkjaldError> {
        let out = core::assign_to_known_voice(&self.pool, &meeting_id, &speaker_id, &known_speaker_id)
            .await
            .map_err(SkjaldError::from_display)?;
        self.engines_spawn_enroll(&meeting_id, &known_speaker_id);
        Ok(SessionSpeakerRenameResult { speaker_id: out.speaker_id, display_name: out.display_name, merged: out.merged })
    }

    /// Corrects one line (the original is kept). `speaker_id` changes the speaker for this line
    /// only. `add_to_vocabulary`: `true` always learns the corrected word, `false` never, `None`
    /// lets the "learn corrected words" preference decide. Returns the stored correction, or `None`
    /// when the line is back to the original.
    pub async fn edit_transcript_line(
        &self,
        meeting_id: String,
        line_id: String,
        text: Option<String>,
        speaker_id: Option<String>,
        add_to_vocabulary: Option<bool>,
    ) -> Result<Option<SessionLineEdit>, SkjaldError> {
        use skjald_core::host::Host;
        let data_dir = self.host.app_data_dir();
        let learn = core::LearnWords::from_option(add_to_vocabulary, || core::auto_add_to_dictionary_preference(&data_dir));
        core::edit_transcript_line(&self.pool, &meeting_id, &line_id, text.as_deref(), speaker_id.as_deref(), learn)
            .await
            .map(|edit| edit.map(|e| SessionLineEdit { line_id: e.line_id, text: e.text, speaker_id: e.speaker_id }))
            .map_err(SkjaldError::from_display)
    }

    /// What the engine heard on a line it was unsure of, and words it may have meant.
    pub async fn line_suggestions(&self, meeting_id: String, line_id: String) -> Result<SessionLineSuggestions, SkjaldError> {
        skjald_core::dictionary::suggest::for_line(&self.pool, &meeting_id, &line_id)
            .await
            .map(|s| SessionLineSuggestions { heard: s.heard, options: s.options })
            .map_err(|e| SkjaldError::Failed { message: format!("Failed to look for alternatives: {}", e) })
    }

    /// Every tag, for the tag picker.
    pub async fn list_tags(&self) -> Result<Vec<SessionTag>, SkjaldError> {
        TagsRepository::list(&self.pool)
            .await
            .map(|tags| tags.into_iter().map(|t| SessionTag { name: t.name }).collect())
            .map_err(|e| SkjaldError::Failed { message: format!("Failed to list tags: {}", e) })
    }

    /// Every destination with the tag it sends for, for "Tag sends its outcome to X on its own".
    pub async fn tag_rules(&self) -> Result<Vec<SessionTagRule>, SkjaldError> {
        skjald_core::database::repositories::webhook::WebhooksRepository::list(&self.pool)
            .await
            .map(|list| {
                list.into_iter()
                    .map(|w| SessionTagRule { name: w.name.clone().unwrap_or_else(|| w.url.clone()), auto_tag: w.auto_tag })
                    .collect()
            })
            .map_err(|e| SkjaldError::Failed { message: format!("Failed to load destinations: {}", e) })
    }

    /// Creates a tag, or returns the existing one with the same name in any casing.
    pub async fn create_tag(&self, name: String) -> Result<SessionTag, SkjaldError> {
        TagsRepository::ensure(&self.pool, &name)
            .await
            .map(|t| SessionTag { name: t.name })
            .map_err(SkjaldError::from_display)
    }

    /// Professional use (Settings), off by default. While it is off the subject, the Draft or Reviewed mark and
    /// their lines in exports are all hidden, so nothing else in the app changes.
    pub async fn professional_use(&self) -> bool {
        skjald_core::professional::is_enabled(&self.pool).await
    }

    pub async fn set_professional_use(&self, on: bool) -> Result<bool, SkjaldError> {
        skjald_core::professional::set_enabled(&self.pool, on).await.map_err(SkjaldError::from_display)?;
        Ok(on)
    }

    /// True when Professional use is on and the write-up is still a Draft: Send asks once before sending.
    pub async fn meeting_needs_review(&self, meeting_id: String) -> bool {
        skjald_core::professional::needs_review(&self.pool, &meeting_id).await
    }

    /// Files a meeting under a person or case (free text). `None` or blank clears it. Returns what was stored.
    pub async fn set_meeting_subject(&self, meeting_id: String, subject: Option<String>) -> Result<Option<String>, SkjaldError> {
        skjald_core::professional::set_subject(&self.pool, &meeting_id, subject.as_deref())
            .await
            .map_err(SkjaldError::from_display)
    }

    /// Marks a write-up Reviewed (returns the time) or back to Draft (returns nil).
    pub async fn set_meeting_reviewed(&self, meeting_id: String, reviewed: bool) -> Result<Option<String>, SkjaldError> {
        skjald_core::professional::set_reviewed(&self.pool, &meeting_id, reviewed)
            .await
            .map_err(SkjaldError::from_display)
    }

    /// Marks a meeting sensitive (its title is hidden in lists and notifications, opening it asks for Face ID or the
    /// passcode) or takes the mark off. Returns what was stored.
    pub async fn set_meeting_sensitive(&self, meeting_id: String, sensitive: bool) -> Result<bool, SkjaldError> {
        skjald_core::professional::set_sensitive(&self.pool, &meeting_id, sensitive)
            .await
            .map_err(SkjaldError::from_display)
    }

    /// Tags (or with `None`, untags) a session. Never sends anything.
    pub async fn set_meeting_tag(&self, meeting_id: String, tag: Option<String>) -> Result<Option<SessionTag>, SkjaldError> {
        TagsRepository::set_meeting_tag(&self.pool, &meeting_id, tag.as_deref())
            .await
            .map(|t| t.map(|t| SessionTag { name: t.name }))
            .map_err(SkjaldError::from_display)
    }
}
