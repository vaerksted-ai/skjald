//! Apple Watch capture, the phone's end, without any UI framework.
//!
//! The watch records and queues audio and never transcribes. A host (the Tauri plugin, or the
//! SwiftUI app's WatchConnectivity receiver) hands each joined recording to
//! [`ingest_recording`], which imports it through the ordinary import pipeline with
//! `ImportOrigin { source: "watch", watch_id }`, stores the markers and the consent record, and
//! only then calls the host's acknowledge callback, so the watch may delete its copy. The watch
//! id is written with the meeting in one transaction (`meetings.watch_id`, unique), so a repeat of
//! the same recording finds its session and skips the import; every later step is idempotent.
//! If anything before the acknowledgement fails, nothing is acknowledged and the file stays in
//! the host's inbox to be offered again.
//!
//! Also here: the settings the watch needs ([`WatchSettings`], [`build_context`]), the participant
//! cards of the consent round trip, the next meeting, and the status the Settings page shows.

use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

use crate::database::repositories::recording_extras::{ConsentParticipant, ConsentRecord, Marker, RecordingExtras, RecordingExtrasRepository};
use crate::importing::{self, ImportContext, ImportOrigin, ImportRequest};
use crate::settings::kv::{get_setting, set_setting};

/// The value of `meetings.source` for a session that came from the watch.
pub use crate::timeline::SOURCE_WATCH;

/// Settings > Apple Watch > "Upload from the watch": with Process on Cloud, a watch with Wi-Fi
/// or cellular uploads without the phone. Off by default.
pub const UPLOAD_KEY: &str = "watch.upload_from_watch";
/// Settings > Apple Watch > "Meeting reminders" (Show on Apple Watch). On by default.
pub const REMINDERS_KEY: &str = "watch.show_reminders";
/// The announcement line the watch shows ("Tell the room"), as the webview last wrote it.
pub const ANNOUNCE_LINE_KEY: &str = "watch.announce_line";
/// Said when the webview has not supplied the region's line yet.
pub const DEFAULT_ANNOUNCE_LINE: &str = "I am recording this meeting with Skjald.";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchImported {
    pub meeting_id: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WatchSettings {
    pub upload_from_watch: bool,
    pub show_reminders: bool,
}

impl Default for WatchSettings {
    fn default() -> Self {
        Self { upload_from_watch: false, show_reminders: true }
    }
}

/// `true`/`false` as stored; anything else (or nothing) is `default`.
pub fn parse_flag(stored: Option<&str>, default: bool) -> bool {
    match stored.map(str::trim) {
        Some("true") | Some("1") | Some("on") => true,
        Some("false") | Some("0") | Some("off") => false,
        _ => default,
    }
}

pub async fn load_settings(pool: &sqlx::SqlitePool) -> WatchSettings {
    let d = WatchSettings::default();
    WatchSettings {
        upload_from_watch: parse_flag(get_setting(pool, UPLOAD_KEY).await.as_deref(), d.upload_from_watch),
        show_reminders: parse_flag(get_setting(pool, REMINDERS_KEY).await.as_deref(), d.show_reminders),
    }
}

/// What Settings > Apple Watch > Status shows.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WatchStatusReport {
    /// False off iOS, or where WatchConnectivity is unavailable: the section stays hidden.
    pub supported: bool,
    pub paired: bool,
    /// The Skjald watch app is installed on the paired watch.
    pub installed: bool,
    /// The watch app is running and in range right now.
    pub reachable: bool,
    /// Recordings waiting to be sent: on the watch (as it last said) plus received here and
    /// not yet imported.
    pub queue_count: u32,
    /// Bytes of the recordings still on the watch.
    pub queue_bytes: u64,
}

impl WatchStatusReport {
    /// The section is worth showing: a watch is paired (design: "shown only when paired").
    pub fn visible(&self) -> bool {
        self.supported && self.paired
    }
}

/// The consent record of a watch recording: what the wearer said or confirmed on the wrist,
/// and (strict jurisdictions) who agreed on the phone. `None` when the watch did not announce
/// (Announce off and a standard region), which reads like an import.
pub fn build_consent(
    announced_at_ms: f64,
    region: &str,
    language: &str,
    strict: bool,
    wording: &str,
    participants: Vec<ConsentParticipant>,
) -> Option<ConsentRecord> {
    use chrono::{TimeZone, Utc};
    if !(announced_at_ms.is_finite() && announced_at_ms > 0.0) {
        return None;
    }
    let at = Utc.timestamp_millis_opt(announced_at_ms as i64).single()?;
    Some(ConsentRecord {
        announced_at: at.to_rfc3339(),
        region: region.to_string(),
        language: language.to_string(),
        wording: wording.to_string(),
        strict,
        participants,
    })
}

/// The extras a watch recording carries: its markers (the consent record is added by the
/// importer, which knows what was agreed).
pub fn extras_for_markers(markers_seconds: &[f64], duration_seconds: f64) -> RecordingExtras {
    let mut markers: Vec<Marker> = markers_seconds
        .iter()
        .copied()
        .filter(|t| t.is_finite() && *t >= 0.0 && (duration_seconds <= 0.0 || *t <= duration_seconds))
        .map(|t| Marker { t })
        .collect();
    markers.sort_by(|a, b| a.t.total_cmp(&b.t));
    RecordingExtras { markers, ..Default::default() }
}

/// "Watch recording, 30 Sep 14:05": what the session is called until it has a better name.
pub fn default_title(started_at_ms: f64) -> String {
    use chrono::{Local, TimeZone};
    let when = if started_at_ms > 0.0 {
        Local.timestamp_millis_opt(started_at_ms as i64).single()
    } else {
        None
    }
    .unwrap_or_else(Local::now);
    format!("Watch recording, {}", when.format("%-d %b %H:%M"))
}

/// "2 of 3 agreed" as numbers. Nobody on the card is "0 of 0", which the watch never starts on.
pub fn consent_tally(people: &[ConsentParticipant]) -> (u32, u32) {
    (people.iter().filter(|p| p.agreed).count() as u32, people.len() as u32)
}

// --- Participant cards and the next meeting (process-wide, in memory) -----------------------

/// A participant card the webview has shown for the watch, by the watch's request id: kept so
/// the consent record of the recording that follows can name who agreed.
pub struct Card {
    pub participants: Vec<ConsentParticipant>,
    pub wording: String,
}

/// A remembered card and the language its wording was shown in, when the host said it.
struct Remembered {
    card: Card,
    language: Option<String>,
}

static CARDS: Mutex<Option<HashMap<String, Remembered>>> = Mutex::new(None);

pub fn remember_card(request_id: &str, card: Card) {
    remember_card_with_language(request_id, card, None);
}

/// Like [`remember_card`], with the language the card's wording was shown in (a Cloud card is
/// English whatever the region), so the consent record can say what the participants saw.
pub fn remember_card_with_language(request_id: &str, card: Card, language: Option<String>) {
    let mut guard = CARDS.lock().unwrap_or_else(|p| p.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() > 32 {
        map.clear(); // cards that never led to a recording; bounded, not precious
    }
    map.insert(request_id.to_string(), Remembered { card, language });
}

pub fn card_for(request_id: &str) -> Option<(Vec<ConsentParticipant>, String)> {
    let guard = CARDS.lock().unwrap_or_else(|p| p.into_inner());
    guard.as_ref()?.get(request_id).map(|r| (r.card.participants.clone(), r.card.wording.clone()))
}

/// What the card showed, when a card with wording was reported for this request id: the wording
/// and its language (`None` when the host did not say).
pub fn shown_for(request_id: &str) -> Option<(String, Option<String>)> {
    let guard = CARDS.lock().unwrap_or_else(|p| p.into_inner());
    let remembered = guard.as_ref()?.get(request_id)?;
    if remembered.card.wording.is_empty() {
        return None;
    }
    Some((remembered.card.wording.clone(), remembered.language.clone()))
}

pub fn forget_card(request_id: &str) {
    if let Some(map) = CARDS.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
        map.remove(request_id);
    }
}

/// The next meeting, as the webview (which reads the calendars) last reported it.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NextMeeting {
    pub title: String,
    pub start_ms: f64,
    #[serde(default)]
    pub place: String,
}

static NEXT_MEETING: Mutex<Option<NextMeeting>> = Mutex::new(None);


/// Saves both switches.
pub async fn store_settings(pool: &sqlx::SqlitePool, settings: WatchSettings) -> Result<WatchSettings, String> {
    set_setting(pool, UPLOAD_KEY, if settings.upload_from_watch { "true" } else { "false" })
        .await
        .map_err(|e| format!("Failed to save Upload from the watch: {e}"))?;
    set_setting(pool, REMINDERS_KEY, if settings.show_reminders { "true" } else { "false" })
        .await
        .map_err(|e| format!("Failed to save Meeting reminders on the watch: {e}"))?;
    Ok(load_settings(pool).await)
}

/// Saves the announcement line the watch shows, when it is not blank.
pub async fn store_announce_line(pool: &sqlx::SqlitePool, line: &str) -> Result<(), String> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(());
    }
    set_setting(pool, ANNOUNCE_LINE_KEY, line).await.map_err(|e| e.to_string())
}

/// The next meeting as the host last reported it (`None` clears it).
pub fn set_next_meeting(next: Option<NextMeeting>) {
    *NEXT_MEETING.lock().unwrap_or_else(|p| p.into_inner()) = next;
}

pub fn next_meeting() -> Option<NextMeeting> {
    NEXT_MEETING.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// What the watch needs to decide without asking: the announce/strict rule, the line, the
/// switches, where processing happens and the next meeting. Only set fields are sent.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchContext {
    pub announce: Option<bool>,
    pub strict: Option<bool>,
    pub announce_line: Option<String>,
    pub show_reminders: Option<bool>,
    pub upload_from_watch: Option<bool>,
    pub process_on: Option<String>,
    pub next_title: Option<String>,
    pub next_start_ms: Option<f64>,
    pub next_place: Option<String>,
}

/// Builds the watch's context from the stored settings. `process_on` is "device" or "cloud" as the
/// host resolved it, or "ask" while write-ups are on Ask each time and Cloud is connected.
pub async fn build_context(pool: &sqlx::SqlitePool, process_on: &str) -> WatchContext {
    let settings = load_settings(pool).await;
    let consent = crate::settings::consent::load_settings(pool).await;
    let next = next_meeting();
    let line = get_setting(pool, ANNOUNCE_LINE_KEY)
        .await
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_ANNOUNCE_LINE.to_string());
    WatchContext {
        announce: Some(crate::settings::consent::load_announce(pool).await),
        strict: Some(consent.strict),
        announce_line: Some(line),
        show_reminders: Some(settings.show_reminders),
        upload_from_watch: Some(settings.upload_from_watch),
        process_on: Some(process_on.to_string()),
        next_title: Some(next.as_ref().map(|n| n.title.clone()).unwrap_or_default()),
        next_start_ms: next.as_ref().map(|n| n.start_ms),
        next_place: next.map(|n| n.place),
    }
}

/// The session already made from this watch recording, if any.
pub async fn meeting_for_watch_id(pool: &sqlx::SqlitePool, watch_id: &str) -> Option<String> {
    sqlx::query_scalar::<_, String>("SELECT id FROM meetings WHERE watch_id = ?")
        .bind(watch_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

/// `(watch id, title)` when `meeting_id` is a watch session: who to tell that its write-up is done.
pub async fn watch_id_for_meeting(pool: &sqlx::SqlitePool, meeting_id: &str) -> Option<(String, String)> {
    let row: Option<(Option<String>, String)> = sqlx::query_as("SELECT watch_id, title FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    row.and_then(|(w, t)| w.map(|w| (w, t)))
}

/// One recording the watch sent, joined into a single file by the host.
#[derive(Debug, Clone, Default)]
pub struct WatchRecording {
    pub id: String,
    /// The joined audio file (m4a).
    pub path: String,
    pub started_at_ms: f64,
    pub duration_seconds: f64,
    pub markers_seconds: Vec<f64>,
    pub consent_request_id: String,
    pub announced_at_ms: f64,
    pub announce_line: String,
}

/// The wording and language the consent record keeps. What the participant card showed wins:
/// its wording and its language (a Cloud card is English whatever the region). With no card
/// wording reported, the watch's own line and the language from the consent settings.
fn recorded_wording(shown: Option<(String, Option<String>)>, watch_line: &str, settings_language: &str) -> (String, String) {
    match shown {
        Some((wording, language)) => {
            let language = language.filter(|l| !l.is_empty()).unwrap_or_else(|| settings_language.to_string());
            (wording, language)
        }
        None => (watch_line.to_string(), settings_language.to_string()),
    }
}

/// What was announced and agreed before this recording started on the wrist.
pub async fn consent_for_recording(pool: &sqlx::SqlitePool, rec: &WatchRecording) -> Option<ConsentRecord> {
    if rec.announced_at_ms <= 0.0 {
        return None;
    }
    let settings = crate::settings::consent::load_settings(pool).await;
    let (wording, language) = recorded_wording(shown_for(&rec.consent_request_id), &rec.announce_line, &settings.language);
    let participants = card_for(&rec.consent_request_id).map(|c| c.0).unwrap_or_default();
    build_consent(rec.announced_at_ms, &settings.region, &language, settings.strict, &wording, participants)
}

/// Recordings are handled one at a time, so two arriving together cannot both pass the duplicate
/// check and import twice.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Imports one received recording, at most once, and calls `acknowledge` only when everything that
/// belongs to it is stored (the session, its markers and its consent record). Returns the session id.
///
/// A failure at any step returns the error without acknowledging. A repeat of the same recording
/// skips the import and redoes the idempotent steps, so a crash between the import and the
/// acknowledgement is repaired by the next call.
pub async fn ingest_recording<A>(ctx: &ImportContext, rec: &WatchRecording, acknowledge: A) -> Result<String>
where
    A: FnOnce(&str) -> Result<()>,
{
    let _turn = ONE_AT_A_TIME.lock().await;
    let pool = &ctx.pool;

    let meeting_id = match meeting_for_watch_id(pool, &rec.id).await {
        Some(id) => id,
        None => {
            let origin = ImportOrigin { source: SOURCE_WATCH, watch_id: Some(rec.id.clone()) };
            let created_at = if rec.started_at_ms > 0.0 {
                chrono::TimeZone::timestamp_millis_opt(&chrono::Utc, rec.started_at_ms as i64).single()
            } else {
                None
            };
            let request = ImportRequest {
                source_path: rec.path.clone(),
                title: default_title(rec.started_at_ms),
                created_at,
                ..Default::default()
            };
            importing::start_import(ctx, request, Some(origin)).await?.meeting_id
        }
    };

    let mut extras = extras_for_markers(&rec.markers_seconds, rec.duration_seconds);
    extras.consent = consent_for_recording(pool, rec).await;
    if !extras.markers.is_empty() || extras.consent.is_some() {
        RecordingExtrasRepository::save(pool, &meeting_id, &extras)
            .await
            .map_err(|e| anyhow!("could not store markers for {meeting_id}: {e}"))?;
    }

    acknowledge(&rec.id)?;
    if !rec.consent_request_id.is_empty() {
        forget_card(&rec.consent_request_id);
    }
    Ok(meeting_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_sorted_and_clamped_to_the_recording() {
        let extras = extras_for_markers(&[30.0, -1.0, f64::NAN, 5.0, 999.0], 60.0);
        let times: Vec<f64> = extras.markers.iter().map(|m| m.t).collect();
        assert_eq!(times, vec![5.0, 30.0]);
        assert!(extras.consent.is_none());
    }

    #[test]
    fn an_unknown_duration_keeps_every_valid_marker() {
        let extras = extras_for_markers(&[400.0, 1.0], 0.0);
        assert_eq!(extras.markers.len(), 2);
    }

    #[tokio::test]
    async fn the_same_watch_recording_cannot_become_two_sessions() {
        let pool = crate::test_support::test_pool().await;
        let insert = |id: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, source, watch_id) VALUES (?, 't', datetime('now'), datetime('now'), 'watch', 'abc')")
                    .bind(id)
                    .execute(&pool)
                    .await
            }
        };
        assert!(insert("m1").await.is_ok());
        assert!(insert("m2").await.is_err(), "a second session for the same watch id is refused");
        assert_eq!(meeting_for_watch_id(&pool, "abc").await.as_deref(), Some("m1"));
        assert_eq!(meeting_for_watch_id(&pool, "other").await, None);
    }

    #[test]
    fn title_uses_the_start_time() {
        assert!(default_title(1_759_000_000_000.0).starts_with("Watch recording, "));
    }

    #[test]
    fn flags_default_when_unset_or_unreadable() {
        assert!(parse_flag(None, true));
        assert!(!parse_flag(None, false));
        assert!(!parse_flag(Some("false"), true));
        assert!(parse_flag(Some(" true "), false));
        assert!(parse_flag(Some("garbage"), true));
    }

    #[tokio::test]
    async fn watch_settings_default_to_reminders_on_and_upload_off() {
        let pool = crate::test_support::test_pool().await;
        assert_eq!(load_settings(&pool).await, WatchSettings { upload_from_watch: false, show_reminders: true });
        set_setting(&pool, UPLOAD_KEY, "true").await.unwrap();
        set_setting(&pool, REMINDERS_KEY, "false").await.unwrap();
        assert_eq!(load_settings(&pool).await, WatchSettings { upload_from_watch: true, show_reminders: false });
    }

    #[test]
    fn the_watch_section_shows_only_for_a_paired_watch() {
        assert!(!WatchStatusReport::default().visible());
        assert!(!WatchStatusReport { supported: true, paired: false, ..Default::default() }.visible());
        assert!(WatchStatusReport { supported: true, paired: true, ..Default::default() }.visible());
        assert!(!WatchStatusReport { supported: false, paired: true, ..Default::default() }.visible());
    }

    #[test]
    fn the_status_serialises_camel_case_for_the_webview() {
        let json = serde_json::to_value(WatchStatusReport {
            supported: true,
            paired: true,
            installed: true,
            reachable: false,
            queue_count: 2,
            queue_bytes: 10,
        })
        .unwrap();
        assert_eq!(json["queueCount"], 2);
        assert_eq!(json["queueBytes"], 10);
        assert_eq!(json["installed"], true);
    }

    #[test]
    fn a_consent_record_needs_an_announcement_time() {
        assert!(build_consent(0.0, "DK", "da", false, "x", vec![]).is_none());
        assert!(build_consent(f64::NAN, "DK", "da", false, "x", vec![]).is_none());
        let record = build_consent(
            1_759_000_000_000.0,
            "DE",
            "de",
            true,
            "Ich nehme auf.",
            vec![ConsentParticipant { name: "Mette".into(), agreed: true }],
        )
        .unwrap();
        assert!(record.strict);
        assert_eq!(record.region, "DE");
        assert_eq!(record.participants.len(), 1);
        assert!(record.announced_at.starts_with("2025-"));
    }

    #[test]
    fn the_card_tally_counts_who_agreed() {
        let p = |n: &str, a: bool| ConsentParticipant { name: n.into(), agreed: a };
        assert_eq!(consent_tally(&[]), (0, 0));
        assert_eq!(consent_tally(&[p("a", true), p("b", false), p("c", true)]), (2, 3));
    }

    #[test]
    fn a_remembered_card_is_found_until_forgotten() {
        remember_card("req-1", Card { participants: vec![ConsentParticipant { name: "A".into(), agreed: true }], wording: "w".into() });
        assert_eq!(card_for("req-1").map(|c| c.1).as_deref(), Some("w"));
        forget_card("req-1");
        assert!(card_for("req-1").is_none());
    }

    // --- the consent record keeps what the card showed ---

    /// The English line a Cloud meeting's card shows when the audio goes (the iPhone's wording).
    const CLOUD_LINE: &str = "I’m recording this meeting. If I send it to Skjald Cloud, the audio is uploaded to Skjald’s service and its AI providers, which may be outside the EU, and deleted after it is written up.";
    const DK_TEXT: &str = "Jeg optager det her møde. Optagelsen og referatet bliver på min maskine.";

    #[test]
    fn a_cloud_card_gives_the_cloud_line_in_english_not_the_watch_line_or_the_settings_language() {
        let shown = Some((CLOUD_LINE.to_string(), Some("en".to_string())));
        let (wording, language) = recorded_wording(shown, DEFAULT_ANNOUNCE_LINE, "da");
        assert_eq!(wording, CLOUD_LINE);
        assert_eq!(language, "en");
    }

    #[test]
    fn a_device_card_gives_todays_text_and_the_region_language() {
        let shown = Some((DK_TEXT.to_string(), Some("da".to_string())));
        let (wording, language) = recorded_wording(shown, DEFAULT_ANNOUNCE_LINE, "da");
        assert_eq!(wording, DK_TEXT);
        assert_eq!(language, "da");
    }

    #[test]
    fn a_card_that_did_not_say_its_language_keeps_the_settings_language() {
        let shown = Some((DK_TEXT.to_string(), None));
        assert_eq!(recorded_wording(shown, DEFAULT_ANNOUNCE_LINE, "da"), (DK_TEXT.to_string(), "da".to_string()));
        let blank = Some((DK_TEXT.to_string(), Some(String::new())));
        assert_eq!(recorded_wording(blank, DEFAULT_ANNOUNCE_LINE, "da").1, "da");
    }

    #[test]
    fn no_card_falls_back_to_the_watch_line_and_the_settings_language() {
        let (wording, language) = recorded_wording(None, DEFAULT_ANNOUNCE_LINE, "da");
        assert_eq!(wording, DEFAULT_ANNOUNCE_LINE);
        assert_eq!(language, "da");
    }

    #[tokio::test]
    async fn the_stored_record_follows_the_card_the_phone_reported() {
        let pool = crate::test_support::test_pool().await;
        let settings_language = crate::settings::consent::load_settings(&pool).await.language;
        let rec = |request_id: &str| WatchRecording {
            announced_at_ms: 1_759_000_000_000.0,
            announce_line: DEFAULT_ANNOUNCE_LINE.into(),
            consent_request_id: request_id.into(),
            ..Default::default()
        };
        let person = || vec![ConsentParticipant { name: "Mette".into(), agreed: true }];

        // A Cloud card: its line and en, with who agreed; not the watch's generic line.
        remember_card_with_language("req-cloud", Card { participants: person(), wording: CLOUD_LINE.into() }, Some("en".into()));
        let cloud = consent_for_recording(&pool, &rec("req-cloud")).await.unwrap();
        assert_eq!(cloud.wording, CLOUD_LINE);
        assert_eq!(cloud.language, "en");
        assert_eq!(cloud.participants.len(), 1);

        // A device card: today's text and the region's language.
        remember_card_with_language("req-device", Card { participants: person(), wording: DK_TEXT.into() }, Some("da".into()));
        let device = consent_for_recording(&pool, &rec("req-device")).await.unwrap();
        assert_eq!(device.wording, DK_TEXT);
        assert_eq!(device.language, "da");

        // A card with no wording (an older host) and no card at all: the watch's line, the settings language.
        remember_card("req-bare", Card { participants: person(), wording: String::new() });
        for id in ["req-bare", "req-none"] {
            let record = consent_for_recording(&pool, &rec(id)).await.unwrap();
            assert_eq!(record.wording, DEFAULT_ANNOUNCE_LINE, "{id}");
            assert_eq!(record.language, settings_language, "{id}");
        }
        forget_card("req-cloud");
        forget_card("req-device");
        forget_card("req-bare");
    }

    // --- ingest ordering ---

    use crate::host::Host;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct QuietHost(PathBuf);
    impl Host for QuietHost {
        fn emit(&self, _event: &str, _payload: serde_json::Value) {}
        fn app_data_dir(&self) -> PathBuf {
            self.0.clone()
        }
    }

    struct FakeEngine {
        fail: bool,
    }
    impl importing::ImportEngine for FakeEngine {
        fn transcribe(
            &self,
            _audio: &Path,
            _request: &importing::TranscribeRequest,
            _progress: importing::ProgressFn<'_>,
        ) -> Result<importing::TranscribeOutput> {
            if self.fail {
                return Err(anyhow!("engine down"));
            }
            Ok(importing::TranscribeOutput {
                lines: vec![importing::TranscribedLine::plain("hello", 0.0, 1000.0)],
                duration_seconds: 60.0,
                warning: None,
            })
        }
    }

    async fn context(dir: &Path, fail: bool) -> ImportContext {
        ImportContext {
            host: Arc::new(QuietHost(dir.to_path_buf())),
            pool: crate::test_support::test_pool().await,
            recordings_dir: dir.join("rec"),
            engine: Some(Arc::new(FakeEngine { fail })),
        }
    }

    fn recording(dir: &Path, id: &str) -> WatchRecording {
        let path = dir.join(format!("{id}.m4a"));
        std::fs::write(&path, b"not really audio").unwrap();
        WatchRecording {
            id: id.into(),
            path: path.to_string_lossy().into(),
            started_at_ms: 1_759_000_000_000.0,
            duration_seconds: 60.0,
            markers_seconds: vec![12.0, 3.0],
            announced_at_ms: 1_759_000_000_000.0,
            ..Default::default()
        }
    }

    /// Runs a future to completion from inside a synchronous callback (needs a multi-thread runtime).
    fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(f))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_session_markers_and_consent_exist_before_the_acknowledgement() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = context(dir.path(), false).await;
        let rec = recording(dir.path(), "w-1");
        let acks = AtomicUsize::new(0);
        let meeting_id = ingest_recording(&ctx, &rec, |id| {
            assert_eq!(id, "w-1");
            let pool = ctx.pool.clone();
            let found = block_on(async move {
                let m = meeting_for_watch_id(&pool, "w-1").await.expect("session exists before the acknowledgement");
                let source: String = sqlx::query_scalar("SELECT source FROM meetings WHERE id = ?").bind(&m).fetch_one(&pool).await.unwrap();
                let markers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meeting_markers WHERE meeting_id = ?").bind(&m).fetch_one(&pool).await.unwrap();
                let consent: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meeting_consent WHERE meeting_id = ?").bind(&m).fetch_one(&pool).await.unwrap();
                (source, markers, consent)
            });
            assert_eq!(found, ("watch".to_string(), 2, 1));
            acks.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(acks.load(Ordering::SeqCst), 1);
        assert_eq!(meeting_for_watch_id(&ctx.pool, "w-1").await, Some(meeting_id));
    }

    #[tokio::test]
    async fn a_failed_import_is_not_acknowledged() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = context(dir.path(), true).await;
        let rec = recording(dir.path(), "w-3");
        let acks = AtomicUsize::new(0);
        let result = ingest_recording(&ctx, &rec, |_| {
            acks.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .await;
        assert!(result.is_err());
        assert_eq!(acks.load(Ordering::SeqCst), 0);
        assert_eq!(meeting_for_watch_id(&ctx.pool, "w-3").await, None);
    }

    #[tokio::test]
    async fn a_failed_acknowledgement_keeps_the_session_and_a_repeat_does_not_import_twice() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = context(dir.path(), false).await;
        let rec = recording(dir.path(), "w-4");
        let first = ingest_recording(&ctx, &rec, |_| Err(anyhow!("watch unreachable"))).await;
        assert!(first.is_err());
        let kept = meeting_for_watch_id(&ctx.pool, "w-4").await.expect("the session stays");
        let acks = AtomicUsize::new(0);
        let again = ingest_recording(&ctx, &rec, |_| {
            acks.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(again, kept);
        assert_eq!(acks.load(Ordering::SeqCst), 1);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meetings WHERE watch_id = 'w-4'").fetch_one(&ctx.pool).await.unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn the_context_carries_the_settings_and_the_next_meeting() {
        let pool = crate::test_support::test_pool().await;
        set_next_meeting(Some(NextMeeting { title: "Standup".into(), start_ms: 5.0, place: "Room 2".into() }));
        let c = build_context(&pool, "device").await;
        assert_eq!(c.process_on.as_deref(), Some("device"));
        assert_eq!(c.show_reminders, Some(true));
        assert_eq!(c.upload_from_watch, Some(false));
        assert_eq!(c.next_title.as_deref(), Some("Standup"));
        assert_eq!(c.announce_line.as_deref(), Some(DEFAULT_ANNOUNCE_LINE));
        set_next_meeting(None);
        assert_eq!(build_context(&pool, "device").await.next_title.as_deref(), Some(""));
    }
}
