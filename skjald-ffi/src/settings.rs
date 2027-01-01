//! Settings: general, meetings/calendar, notifications, send-to destinations, privacy, language.
//!
//! Owned by the "settings" feature. Thin: every function converts a `skjald_core::settings` result
//! into a record. Preferences kept in the app data directory's JSON files (theme, voices, calendar
//! choices, languages, notifications) are synchronous; anything that touches the database is async.

use std::path::PathBuf;

use skjald_core::settings::{
    consent, destinations, notifications, privacy, retention, store, vocabulary, voices,
};

use crate::{SkjaldCore, SkjaldError};

/// Tells the core which country the device is in, so "Where you record" starts from it instead of Denmark: pass the
/// phone's Region (`Locale.current.region?.identifier`, or a locale tag such as `de_DE`). Call once at launch, before the
/// first recording. A country the person chose in Settings still wins. Anything with no country in it clears the hint.
#[uniffi::export]
pub fn consent_set_host_region(tag: String) {
    consent::set_host_region(&tag);
}

impl SkjaldCore {
    fn data_dir(&self) -> PathBuf {
        use skjald_core::host::Host;
        self.host.app_data_dir()
    }

    /// The recordings folders the app manages: file deletions (retention, erasure, "Delete
    /// everything") are confined to session folders inside these. Same place the Tauri app's iOS
    /// build records into.
    pub(crate) fn recordings_roots(&self) -> Vec<PathBuf> {
        vec![self.data_dir().join("skjald-recordings")]
    }
}

fn failed(message: String) -> SkjaldError {
    SkjaldError::Failed { message }
}

// --- General -------------------------------------------------------------------------------

/// Where you record: the country whose rule and announcement language apply.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ConsentSettings {
    pub region: String,
    /// Everyone must agree before anything is kept.
    pub strict: bool,
    /// Language of the announcement.
    pub language: String,
    /// "user" once a country has been chosen, else "detected".
    pub source: String,
}

impl From<consent::ConsentSettings> for ConsentSettings {
    fn from(c: consent::ConsentSettings) -> Self {
        ConsentSettings { region: c.region, strict: c.strict, language: c.language, source: c.source }
    }
}

/// Settings > Notifications, as the page shows it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct NotificationPrefs {
    /// "off", "5", "10" or "15" (minutes before a calendar meeting).
    pub reminder: String,
    /// "Write-up is ready".
    pub write_up_ready: bool,
    /// "Import finished".
    pub import_finished: bool,
    /// "Recording paused by a call".
    pub recording_paused: bool,
}

impl NotificationPrefs {
    fn from_settings(s: &notifications::NotificationSettings) -> Self {
        let p = &s.notification_preferences;
        NotificationPrefs {
            reminder: notifications::reminder_choice(p).to_string(),
            write_up_ready: p.show_transcription_complete,
            import_finished: p.show_import_finished,
            recording_paused: p.show_recording_paused,
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// "system", "dark" or "light".
    pub fn theme_preference(&self) -> String {
        store::theme(&self.data_dir())
    }

    /// Saves the theme and returns what was stored (anything unknown is "system").
    pub fn set_theme_preference(&self, theme: String) -> Result<String, SkjaldError> {
        store::set_theme(&self.data_dir(), &theme).map_err(failed)
    }

    pub async fn consent_settings(&self) -> ConsentSettings {
        consent::load_settings(&self.pool).await.into()
    }

    pub async fn set_consent_region(&self, region: String) -> Result<ConsentSettings, SkjaldError> {
        consent::store_region(&self.pool, &region).await.map(Into::into).map_err(failed)
    }

    /// "Announce before recording". On by default.
    pub async fn announce_before_recording(&self) -> bool {
        consent::load_announce(&self.pool).await
    }

    pub async fn set_announce_before_recording(&self, enabled: bool) -> Result<bool, SkjaldError> {
        consent::store_announce(&self.pool, enabled).await.map_err(failed)
    }

    /// The language outcomes are written in; `None` is Auto (the transcript's own language).
    pub fn outcome_language(&self) -> Option<String> {
        store::outcome_language(&self.data_dir())
    }

    pub fn set_outcome_language(&self, code: Option<String>) -> Result<(), SkjaldError> {
        store::set_outcome_language(&self.data_dir(), code.as_deref()).map_err(failed)
    }

    /// The language people speak in meetings: "auto", "da", "en" or "de".
    pub fn spoken_language(&self) -> String {
        store::spoken_language(&self.data_dir())
    }

    pub fn set_spoken_language(&self, language: String) -> Result<(), SkjaldError> {
        store::set_spoken_language(&self.data_dir(), &language).map_err(failed)?;
        // Import and "transcribe again" read in it when nothing else says, and it decides which engine reads.
        crate::engines::ROUTER.set_spoken_language(Some(language));
        Ok(())
    }

    // --- Notifications ---------------------------------------------------------------------

    pub fn notification_prefs(&self) -> NotificationPrefs {
        NotificationPrefs::from_settings(&notifications::load(&self.data_dir()))
    }

    /// Applies the page's choices to the stored notification settings and returns what is stored.
    pub fn set_notification_prefs(&self, prefs: NotificationPrefs) -> Result<NotificationPrefs, SkjaldError> {
        let dir = self.data_dir();
        let mut settings = notifications::load(&dir);
        notifications::with_reminder_choice(&mut settings.notification_preferences, &prefs.reminder).map_err(failed)?;
        settings.notification_preferences.show_transcription_complete = prefs.write_up_ready;
        settings.notification_preferences.show_import_finished = prefs.import_finished;
        settings.notification_preferences.show_recording_paused = prefs.recording_paused;
        notifications::save(&dir, &settings).map_err(failed)?;
        Ok(NotificationPrefs::from_settings(&settings))
    }

    // --- Meetings: Apple Calendar ------------------------------------------------------------

    /// Whether Skjald uses the device's calendars (the preference; the permission is iOS's).
    pub fn apple_calendar_enabled(&self) -> bool {
        store::apple_calendar_enabled(&self.data_dir())
    }

    pub fn set_apple_calendar_enabled(&self, enabled: bool) -> Result<(), SkjaldError> {
        store::set_apple_calendar_enabled(&self.data_dir(), enabled).map_err(failed)
    }

    /// The person's explicit calendar choices. A calendar with no entry follows its kind.
    pub fn apple_calendar_overrides(&self) -> Vec<CalendarOverride> {
        let mut all: Vec<CalendarOverride> = store::apple_calendar_overrides(&self.data_dir())
            .into_iter()
            .map(|(id, included)| CalendarOverride { id, included })
            .collect();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }

    pub fn set_apple_calendar_included(&self, id: String, included: bool) -> Result<(), SkjaldError> {
        store::set_apple_calendar_included(&self.data_dir(), &id, included).map_err(failed)
    }

    /// Whether a calendar counts: the explicit choice if there is one, else its kind's default
    /// (subscribed and birthday calendars are off).
    pub fn calendar_included(&self, kind: String, explicit: Option<bool>) -> bool {
        store::calendar_included(&kind, explicit)
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CalendarOverride {
    pub id: String,
    pub included: bool,
}

// --- Language: vocabulary ------------------------------------------------------------------

/// One word or name the transcriber is told about.
#[derive(Debug, Clone, uniffi::Record)]
pub struct VocabularyTerm {
    pub id: String,
    pub term: String,
    pub source: String,
    pub frequency: i64,
    /// What the engine wrote instead, when a correction taught it this word.
    pub misheard: Option<String>,
    /// How often the person corrected this word (0 when never).
    pub corrected: i64,
}

impl From<vocabulary::VocabularyTerm> for VocabularyTerm {
    fn from(t: vocabulary::VocabularyTerm) -> Self {
        VocabularyTerm {
            id: t.id,
            term: t.term,
            source: t.source,
            frequency: t.frequency,
            misheard: t.misheard,
            corrected: t.corrected,
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    pub async fn vocabulary(&self) -> Result<Vec<VocabularyTerm>, SkjaldError> {
        vocabulary::list_terms(&self.pool)
            .await
            .map(|rows| rows.into_iter().map(Into::into).collect())
            .map_err(failed)
    }

    /// Adds a word; a word already there (in any casing) comes back as the existing entry.
    pub async fn add_vocabulary_term(&self, term: String) -> Result<VocabularyTerm, SkjaldError> {
        vocabulary::add_term(&self.pool, &term).await.map(Into::into).map_err(failed)
    }

    pub async fn rename_vocabulary_term(&self, id: String, term: String) -> Result<(), SkjaldError> {
        vocabulary::rename_term(&self.pool, &id, &term).await.map_err(failed)
    }

    pub async fn remove_vocabulary_term(&self, id: String) -> Result<(), SkjaldError> {
        vocabulary::remove_term(&self.pool, &id).await.map_err(failed)
    }

    /// "Learn the words I correct". On by default.
    pub fn learn_corrected_words(&self) -> bool {
        store::auto_add_to_dictionary(&self.data_dir())
    }

    pub fn set_learn_corrected_words(&self, on: bool) -> Result<(), SkjaldError> {
        store::set_auto_add_to_dictionary(&self.data_dir(), on).map_err(failed)
    }
}

// --- Send to -------------------------------------------------------------------------------

#[derive(Debug, Clone, uniffi::Record)]
pub struct SettingsDestinationResult {
    pub ok: bool,
    pub status: String,
    pub response_status_code: Option<i64>,
    pub last_error: Option<String>,
    pub attempt_count: i64,
    pub max_attempts: i64,
    /// RFC3339.
    pub at: String,
}

/// A place an outcome can go (a webhook with a name). The signing secret is never part of this.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SettingsDestination {
    pub id: String,
    pub name: String,
    pub url: String,
    pub send_transcript: bool,
    pub send_consent: bool,
    pub auto_tag: Option<String>,
    pub enabled: bool,
    pub last_result: Option<SettingsDestinationResult>,
}

impl From<destinations::Destination> for SettingsDestination {
    fn from(d: destinations::Destination) -> Self {
        SettingsDestination {
            id: d.id,
            name: d.name,
            url: d.url,
            send_transcript: d.send_transcript,
            send_consent: d.send_consent,
            auto_tag: d.auto_tag,
            enabled: d.enabled,
            last_result: d.last_result.map(|r| SettingsDestinationResult {
                ok: r.ok,
                status: r.status,
                response_status_code: r.response_status_code,
                last_error: r.last_error,
                attempt_count: r.attempt_count,
                max_attempts: r.max_attempts,
                at: r.at.to_rfc3339(),
            }),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DestinationTest {
    pub ok: bool,
    pub status_code: Option<u32>,
    pub status_text: Option<String>,
    pub elapsed_ms: u64,
    pub error: Option<String>,
    /// Why the endpoint refused, in its own words, when it said. Only for a non-2xx answer.
    pub detail: Option<String>,
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Oldest first.
    pub async fn send_to_destinations(&self) -> Result<Vec<SettingsDestination>, SkjaldError> {
        destinations::list_destinations(&self.pool)
            .await
            .map(|rows| rows.into_iter().map(Into::into).collect())
            .map_err(failed)
    }

    pub async fn set_destination_enabled(&self, id: String, enabled: bool) -> Result<bool, SkjaldError> {
        destinations::toggle_destination(&self.pool, &id, enabled).await.map_err(failed)
    }

    /// A fresh signing secret for the New webhook form (shown once).
    pub fn generate_webhook_secret(&self) -> String {
        destinations::generate_secret()
    }

    /// One signed POST of a sample outcome (`X-Skjald-Event: test.ping`); not retried, not logged.
    pub async fn test_destination(
        &self,
        url: String,
        secret: String,
        send_transcript: bool,
        send_consent: bool,
    ) -> Result<DestinationTest, SkjaldError> {
        let r = destinations::test_destination(&url, &secret, send_transcript, send_consent, env!("CARGO_PKG_VERSION"))
            .await
            .map_err(failed)?;
        Ok(DestinationTest {
            ok: r.ok,
            status_code: r.status_code.map(u32::from),
            status_text: r.status_text,
            elapsed_ms: r.elapsed_ms as u64,
            error: r.error,
            detail: r.detail,
        })
    }

    pub async fn create_destination(
        &self,
        name: String,
        url: String,
        secret: String,
        send_transcript: bool,
        send_consent: bool,
    ) -> Result<SettingsDestination, SkjaldError> {
        destinations::create_destination(&self.pool, &name, &url, &secret, send_transcript, send_consent)
            .await
            .map(Into::into)
            .map_err(failed)
    }

    pub async fn delete_destination(&self, id: String) -> Result<bool, SkjaldError> {
        destinations::delete_destination(&self.pool, &id).await.map_err(failed)
    }
}

// --- Privacy: keep and delete --------------------------------------------------------------

#[derive(Debug, Clone, uniffi::Record)]
pub struct SettingsHoldRow {
    pub id: String,
    pub title: String,
    /// RFC3339 when held; none when it follows the schedule.
    pub held_at: Option<String>,
}

/// The retention schedule: "7d", "30d", "90d" or "keep" for recordings (audio) and for transcripts
/// and outcomes (text).
#[derive(Debug, Clone, uniffi::Record)]
pub struct SettingsRetention {
    pub audio: String,
    pub text: String,
    pub delete_audio_after_outcome: bool,
    /// Recordings the schedule deletes next, and when (the earliest day).
    pub next_count: u64,
    pub next_date: Option<String>,
    /// Held sessions, then the next ones due.
    pub holds: Vec<SettingsHoldRow>,
}

fn period_key(p: retention::Period) -> String {
    match p {
        retention::Period::Days7 => "7d",
        retention::Period::Days30 => "30d",
        retention::Period::Days90 => "90d",
        retention::Period::Keep => "keep",
    }
    .to_string()
}

impl From<retention::RetentionView> for SettingsRetention {
    fn from(v: retention::RetentionView) -> Self {
        SettingsRetention {
            audio: period_key(v.settings.audio),
            text: period_key(v.settings.text),
            delete_audio_after_outcome: v.settings.delete_audio_after_outcome,
            next_count: v.next_count as u64,
            next_date: v.next_date,
            holds: v
                .holds
                .into_iter()
                .map(|h| SettingsHoldRow { id: h.id, title: h.title, held_at: h.held_at })
                .collect(),
        }
    }
}

/// What a change of schedule would delete right away.
#[derive(Debug, Clone, uniffi::Record)]
pub struct RetentionImpact {
    /// Sessions whose transcript and outcome would go (and their audio).
    pub sessions: u64,
    /// Further sessions that would only lose their recording.
    pub recordings: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SettingsStorage {
    pub sessions: u64,
    pub bytes: u64,
    pub audio_bytes: u64,
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    pub async fn retention(&self) -> Result<SettingsRetention, SkjaldError> {
        retention::view(&self.pool).await.map(Into::into).map_err(|e| failed(format!("Failed to load retention: {e}")))
    }

    /// Stores any of the settings and applies the schedule at once.
    pub async fn set_retention(
        &self,
        audio: Option<String>,
        text: Option<String>,
        delete_audio_after_outcome: Option<bool>,
    ) -> Result<SettingsRetention, SkjaldError> {
        retention::set_retention(&self.pool, &self.recordings_roots(), audio, text, delete_audio_after_outcome)
            .await
            .map(Into::into)
            .map_err(failed)
    }

    pub async fn preview_retention(
        &self,
        audio: Option<String>,
        text: Option<String>,
    ) -> Result<RetentionImpact, SkjaldError> {
        retention::preview_retention(&self.pool, audio, text)
            .await
            .map(|i| RetentionImpact { sessions: i.sessions as u64, recordings: i.recordings as u64 })
            .map_err(failed)
    }

    pub async fn set_hold(&self, meeting_id: String, held: bool) -> Result<(), SkjaldError> {
        retention::set_hold(&self.pool, &meeting_id, held).await.map_err(failed)
    }

    pub async fn storage_summary(&self) -> Result<SettingsStorage, SkjaldError> {
        retention::storage(&self.pool)
            .await
            .map(|s| SettingsStorage { sessions: s.sessions as u64, bytes: s.bytes, audio_bytes: s.audio_bytes })
            .map_err(failed)
    }

    /// "Free up": deletes every recording except held ones; keeps all text. Returns how many sessions.
    pub async fn free_up_audio(&self) -> Result<u64, SkjaldError> {
        retention::free_up_audio(&self.pool, &self.recordings_roots()).await.map(|n| n as u64).map_err(failed)
    }
}

// --- Privacy: voices and delete everything ---------------------------------------------------

#[derive(Debug, Clone, uniffi::Record)]
pub struct WipeReport {
    pub sessions_deleted: u64,
    /// Sessions on legal hold, kept.
    pub sessions_held: u64,
    /// Session folders still on disk afterwards.
    pub folders_left: u64,
    /// Sessions whose folder could not be found on disk at all; nothing was removed for them.
    pub folders_not_found: u64,
    /// Leftover folders no session pointed at, swept out of the recordings folders.
    pub orphan_folders_removed: u64,
    pub vocabulary_deleted: u64,
    pub dictations_deleted: u64,
    pub voices_deleted: u64,
}

/// What the recording screen plays when it appears (see `store::RecordingIntro`).
#[derive(Debug, Clone, uniffi::Record)]
pub struct RecordingIntro {
    /// The one-time "Tap the wave to mark a moment" cue has not been shown yet.
    pub show_mark_hint: bool,
    /// This is the first take of the day: play the CRT power-on.
    pub play_power_on: bool,
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// The recording screen's first-time cues, for today.
    pub fn recording_intro(&self) -> RecordingIntro {
        let intro = store::recording_intro(&self.data_dir(), &store::local_day());
        RecordingIntro { show_mark_hint: intro.show_mark_hint, play_power_on: intro.play_power_on }
    }

    /// The recording screen has appeared with its cues: the coach mark is done for good and the
    /// power-on for today.
    pub fn note_recording_intro_shown(&self) -> Result<(), SkjaldError> {
        store::note_recording_intro_shown(&self.data_dir(), &store::local_day()).map_err(failed)
    }

    /// Whether Skjald remembers voices (naming a voice keeps a voice print on the device). On by default.
    pub fn remember_voices(&self) -> bool {
        store::remember_voices(&self.data_dir())
    }

    pub fn set_remember_voices(&self, on: bool) -> Result<(), SkjaldError> {
        store::set_remember_voices(&self.data_dir(), on).map_err(failed)
    }

    /// Whether model downloads wait for Wi-Fi (Settings > Models, "Download on Wi-Fi only"). On by default.
    /// The app's background downloader reads it before every transfer.
    pub fn models_wifi_only(&self) -> bool {
        store::models_wifi_only(&self.data_dir())
    }

    pub fn set_models_wifi_only(&self, on: bool) -> Result<(), SkjaldError> {
        store::set_models_wifi_only(&self.data_dir(), on).map_err(failed)
    }

    /// Deletes every voice print; names and lines stay. Returns how many voices had one.
    pub async fn forget_voice_prints(&self) -> Result<u64, SkjaldError> {
        voices::forget_all_voice_prints(&self.pool)
            .await
            .map(|r| r.voice_prints_deleted as u64)
            .map_err(|e| failed(format!("Failed to forget the voice prints: {e}")))
    }

    /// "Delete everything". The phrase is checked here, so a caller that skips the dialog cannot skip
    /// it. Emits `wipe-progress { done, total }`. Refuses while a recording runs: the wipe also removes
    /// folders no session points at, and a take in progress has no session row until it is saved. The
    /// check lives here, not only in the dialog (the app's `SettingsHooks.isRecording` is not wired).
    pub async fn delete_everything(&self, confirmation: String) -> Result<WipeReport, SkjaldError> {
        if !privacy::wipe::phrase_matches(&confirmation) {
            return Err(failed(format!("Type \"{}\" to confirm.", privacy::wipe::CONFIRM_PHRASE)));
        }
        if self.recording().state().is_recording {
            return Err(failed("Stop the recording first.".to_string()));
        }
        let host = self.host.clone();
        let report = privacy::wipe::wipe(&self.pool, &self.recordings_roots(), move |done, total| {
            use skjald_core::host::Host;
            host.emit("wipe-progress", serde_json::json!({ "done": done, "total": total }));
        })
        .await
        .map_err(failed)?;
        Ok(WipeReport {
            sessions_deleted: report.sessions_deleted as u64,
            sessions_held: report.sessions_held as u64,
            folders_left: report.folders_left as u64,
            folders_not_found: report.folders_not_found as u64,
            orphan_folders_removed: report.orphan_folders_removed as u64,
            vocabulary_deleted: report.vocabulary_deleted as u64,
            dictations_deleted: report.dictations_deleted as u64,
            voices_deleted: report.voices_deleted as u64,
        })
    }
}

// --- Privacy: "Someone asked to be removed" ----------------------------------------------------

#[derive(Debug, Clone, uniffi::Record)]
pub struct ErasureMatch {
    pub meeting_id: String,
    pub title: String,
    /// RFC3339.
    pub started_at: String,
    pub line_count: u64,
    pub mention_count: u64,
    /// On legal hold: an erasure will skip it.
    pub held: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ErasureSearch {
    pub query: String,
    pub matches: Vec<ErasureMatch>,
    pub total_lines: u64,
    pub voice_prints: u64,
    pub other_mentions: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct HeldSession {
    pub meeting_id: String,
    pub title: String,
}

/// What was done, and when. Holds no name.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ErasureReceipt {
    pub id: String,
    /// RFC3339.
    pub applied_at: String,
    /// "replace", "removeLines" or "deleteSessions".
    pub mode: String,
    pub sessions_acted: u64,
    pub lines_removed: u64,
    pub mentions_replaced: u64,
    pub outcomes_queued: u64,
    pub outcomes_blanked: u64,
    pub voice_prints_deleted: u64,
    pub other_records_scrubbed: u64,
    pub skipped_held: Vec<HeldSession>,
    pub complete: bool,
}

/// The result of applying an erasure, before the host has rewritten the outcomes that were blanked.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ErasureRun {
    pub receipt: ErasureReceipt,
    /// Sessions whose outcome was blanked: write each again, then call `finish_erasure`.
    pub rewrite_outcomes: Vec<String>,
    /// Sessions whose folder was rewritten: `meeting.md` is rebuilt from the database for each.
    pub regenerate_markdown: Vec<String>,
}

fn mode_key(mode: privacy::erasure::ErasureMode) -> String {
    match mode {
        privacy::erasure::ErasureMode::Replace => "replace",
        privacy::erasure::ErasureMode::RemoveLines => "removeLines",
        privacy::erasure::ErasureMode::DeleteSessions => "deleteSessions",
    }
    .to_string()
}

impl From<privacy::erasure::ErasureReceipt> for ErasureReceipt {
    fn from(r: privacy::erasure::ErasureReceipt) -> Self {
        ErasureReceipt {
            mode: mode_key(r.mode),
            id: r.id,
            applied_at: r.applied_at,
            sessions_acted: r.sessions_acted as u64,
            lines_removed: r.lines_removed as u64,
            mentions_replaced: r.mentions_replaced as u64,
            outcomes_queued: r.outcomes_queued as u64,
            outcomes_blanked: r.outcomes_blanked as u64,
            voice_prints_deleted: r.voice_prints_deleted as u64,
            other_records_scrubbed: r.other_records_scrubbed as u64,
            skipped_held: r
                .skipped_held
                .into_iter()
                .map(|h| HeldSession { meeting_id: h.meeting_id, title: h.title })
                .collect(),
            complete: r.complete,
        }
    }
}

fn parse_mode(mode: &str) -> Result<privacy::erasure::ErasureMode, SkjaldError> {
    match mode {
        "replace" => Ok(privacy::erasure::ErasureMode::Replace),
        "removeLines" => Ok(privacy::erasure::ErasureMode::RemoveLines),
        "deleteSessions" => Ok(privacy::erasure::ErasureMode::DeleteSessions),
        other => Err(failed(format!("Unknown erasure mode: {other}"))),
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Where a name appears. Changes nothing; the name is not kept.
    pub async fn erasure_search(&self, query: String) -> Result<ErasureSearch, SkjaldError> {
        let r = privacy::erasure::search(&self.pool, &query).await.map_err(failed)?;
        Ok(ErasureSearch {
            query: r.query,
            matches: r
                .matches
                .into_iter()
                .map(|m| ErasureMatch {
                    meeting_id: m.meeting_id,
                    title: m.title,
                    started_at: m.started_at,
                    line_count: m.line_count as u64,
                    mention_count: m.mention_count as u64,
                    held: m.held,
                })
                .collect(),
            total_lines: r.total_lines as u64,
            voice_prints: r.voice_prints as u64,
            other_mentions: r.other_mentions as u64,
        })
    }

    /// Applies a request ("replace", "removeLines" or "deleteSessions"). Emits `erasure-progress
    /// { done, total }`. The caller rewrites the outcomes in `rewrite_outcomes` (the intelligence
    /// workstream's `write_outcome`) and then calls `finish_erasure`.
    pub async fn erasure_apply(&self, query: String, mode: String) -> Result<ErasureRun, SkjaldError> {
        let mode = parse_mode(&mode)?;
        let host = self.host.clone();
        let run = privacy::erasure::run_erasure(&self.pool, &self.recordings_roots(), &query, mode, move |done, total| {
            use skjald_core::host::Host;
            host.emit("erasure-progress", serde_json::json!({ "done": done, "total": total }));
        })
        .await
        .map_err(failed)?;
        Ok(ErasureRun {
            receipt: run.receipt.into(),
            rewrite_outcomes: run.rewrite_outcomes,
            regenerate_markdown: run.regenerate_markdown,
        })
    }

    /// Records how many blanked outcomes were rewritten and how many stayed blank, and returns the receipt.
    pub async fn finish_erasure(
        &self,
        receipt_id: String,
        outcomes_queued: u64,
        outcomes_blanked: u64,
    ) -> Result<ErasureReceipt, SkjaldError> {
        privacy::erasure::set_outcome_results(&self.pool, &receipt_id, outcomes_queued as usize, outcomes_blanked as usize)
            .await
            .map_err(|e| failed(format!("Failed to save the receipt: {e}")))?;
        privacy::erasure::get_receipt(&self.pool, &receipt_id)
            .await
            .map_err(|e| failed(format!("Failed to read the receipt: {e}")))?
            .map(Into::into)
            .ok_or_else(|| failed("The receipt could not be read back".to_string()))
    }

    pub async fn erasure_receipts(&self) -> Result<Vec<ErasureReceipt>, SkjaldError> {
        privacy::erasure::list_receipts(&self.pool)
            .await
            .map(|rows| rows.into_iter().map(Into::into).collect())
            .map_err(|e| failed(format!("Failed to load receipts: {e}")))
    }
}

// --- Privacy: processing record and audit trail ------------------------------------------------

/// What the device itself can say about where the data lives; the core cannot probe iOS.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SettingsHostFacts {
    /// The hardware identifier ("iPhone15,2").
    pub device: String,
    /// "iPhone", "iPad", "Mac" or "computer".
    pub device_kind: String,
    /// iPhone and iPad: whether a passcode is set (`None` when iOS cannot say).
    pub passcode_set: Option<bool>,
    /// Whether every file under the app's data directories read back with Data Protection class
    /// `completeUntilFirstUserAuthentication` (`None` where not checked).
    pub data_protection_verified: Option<bool>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RecordTranscription {
    /// "Whisper", "Parakeet", or the provider's own name.
    pub engine: String,
    pub provider: String,
    pub model: String,
    pub on_device: bool,
    /// For one meeting: the engines that read it, as provider keys in order of first use ("localWhisper", "hviske").
    /// Empty for the device-wide record.
    pub engines: Vec<String>,
    /// For one meeting: the language it was read in ("da", or "da,en" when auto-detect heard both).
    pub language: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RecordOutcome {
    pub provider: String,
    pub model: String,
    pub on_device: bool,
    pub sends_transcript_off_device: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RecordRetention {
    pub audio: String,
    pub text: String,
    pub delete_audio_after_outcome: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RecordDestination {
    pub name: String,
    pub host: String,
    pub sends_transcript: bool,
}

/// The facts a record of processing asks for, read from what this device is configured to do.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ProcessingRecord {
    pub device: String,
    pub device_kind: String,
    pub transcription: RecordTranscription,
    pub outcome: RecordOutcome,
    pub retention: RecordRetention,
    pub destinations: Vec<RecordDestination>,
    /// True only when the device was shown to encrypt what Skjald stores; false when shown not to;
    /// none when it cannot be known.
    pub encrypted_at_rest: Option<bool>,
    /// "fileVault", "dataProtection", "passcode", or none.
    pub encrypted_at_rest_by: Option<String>,
    pub passcode_set: Option<bool>,
    /// Always false: Skjald adds no encryption of its own.
    pub app_level_encryption: bool,
    pub consent_regions_used: Vec<String>,
    /// "device" or "cloud": what happens, not what was chosen.
    pub process_on: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct AuditEvent {
    /// RFC3339.
    pub at: String,
    /// "started", "consent", "transcribed", "edited", "outcomeWritten", "outcomeSent" or "erased".
    pub kind: String,
    /// The event's facts as JSON (keys depend on `kind`; counts, names of destinations and dates,
    /// never transcript text).
    pub detail_json: String,
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    pub async fn processing_record(&self, facts: SettingsHostFacts) -> Result<ProcessingRecord, SkjaldError> {
        let r = privacy::record::build_record(&self.pool, host_facts(facts)).await.map_err(failed)?;
        Ok(ffi_record(r))
    }

    /// The same for one session: the transcription names the engine(s) and language that actually read it (a Danish
    /// meeting read by hviske, an English one by Whisper), not the device-wide setting. A session from before this was
    /// stored gets the device-wide record.
    pub async fn processing_record_for_session(&self, meeting_id: String, facts: SettingsHostFacts) -> Result<ProcessingRecord, SkjaldError> {
        let r = privacy::record::build_record_for_meeting(&self.pool, host_facts(facts), &meeting_id).await.map_err(failed)?;
        Ok(ffi_record(r))
    }

    /// What happened to a session, when, oldest first.
    pub async fn audit_trail(&self, meeting_id: String) -> Result<Vec<AuditEvent>, SkjaldError> {
        privacy::audit::build_trail(&self.pool, &meeting_id)
            .await
            .map(|events| {
                events
                    .into_iter()
                    .map(|e| AuditEvent {
                        at: e.at,
                        kind: serde_json::to_value(e.kind)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_string))
                            .unwrap_or_default(),
                        detail_json: e.detail.to_string(),
                    })
                    .collect()
            })
            .map_err(failed)
    }
}

// --- Language: speakers across sessions ----------------------------------------------------------

/// A voice, as the Language page's Speakers card lists it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SettingsVoice {
    pub id: String,
    pub name: String,
    /// False while the name is still diarization's placeholder ("Speaker 2").
    pub named: bool,
    pub lines: i64,
    pub share: f64,
    /// Sessions the voice appears in.
    pub sessions: i64,
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Every voice across sessions, most talk first (the owner's own voice is not listed).
    pub async fn settings_voices(&self) -> Result<Vec<SettingsVoice>, SkjaldError> {
        skjald_core::settings::people::list_voices(&self.pool)
            .await
            .map(|rows| {
                rows.into_iter()
                    .map(|v| SettingsVoice {
                        id: v.id,
                        name: v.name,
                        named: v.named,
                        lines: v.lines,
                        share: v.share,
                        sessions: v.sessions,
                    })
                    .collect()
            })
            .map_err(failed)
    }

    /// Names a voice in every session it appears in; an empty name clears it. Returns the stored name.
    pub async fn settings_name_voice(&self, speaker_id: String, name: String) -> Result<String, SkjaldError> {
        skjald_core::settings::people::name_voice(&self.pool, &speaker_id, &name).await.map_err(failed)
    }
}

fn host_facts(facts: SettingsHostFacts) -> privacy::record::HostFacts {
    privacy::record::HostFacts {
        device: facts.device,
        device_kind: facts.device_kind,
        disk_encrypted: None,
        disk_encrypted_by: None,
        passcode_set: facts.passcode_set,
        data_protection_verified: facts.data_protection_verified,
    }
}

fn ffi_record(r: privacy::record::ProcessingRecord) -> ProcessingRecord {
    ProcessingRecord {
            device: r.device,
            device_kind: r.device_kind,
            transcription: RecordTranscription {
                engines: r.transcription.engines,
                language: r.transcription.language,
                engine: r.transcription.engine,
                provider: r.transcription.provider,
                model: r.transcription.model,
                on_device: r.transcription.on_device,
            },
            outcome: RecordOutcome {
                provider: r.outcome.provider,
                model: r.outcome.model,
                on_device: r.outcome.on_device,
                sends_transcript_off_device: r.outcome.sends_transcript_off_device,
            },
            retention: RecordRetention {
                audio: period_key(r.retention.audio),
                text: period_key(r.retention.text),
                delete_audio_after_outcome: r.retention.delete_audio_after_outcome,
            },
            destinations: r
                .destinations
                .into_iter()
                .map(|d| RecordDestination { name: d.name, host: d.host, sends_transcript: d.sends_transcript })
                .collect(),
            encrypted_at_rest: r.encrypted_at_rest,
            encrypted_at_rest_by: r.encrypted_at_rest_by,
            passcode_set: r.passcode_set,
            app_level_encryption: r.app_level_encryption,
            consent_regions_used: r.consent_regions_used,
            process_on: r.process_on,
    }
}
