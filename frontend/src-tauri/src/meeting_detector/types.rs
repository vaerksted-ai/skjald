use serde::{Deserialize, Serialize};

/// Online meeting platforms this module knows how to recognize.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeetingPlatform {
    Zoom,
    GoogleMeet,
    MicrosoftTeams,
}

impl MeetingPlatform {
    pub fn label(&self) -> &'static str {
        match self {
            MeetingPlatform::Zoom => "Zoom",
            MeetingPlatform::GoogleMeet => "Google Meet",
            MeetingPlatform::MicrosoftTeams => "Microsoft Teams",
        }
    }

    /// Lowercase, DB-friendly slug persisted in `meetings.platform`. Diarization only
    /// ever checks this column for `is_some()`, so the exact spelling isn't load-bearing
    /// elsewhere - kept distinct from `label()` purely so a future UI change to `label()`
    /// can't silently change what's stored in the database.
    pub fn as_slug(&self) -> &'static str {
        match self {
            MeetingPlatform::Zoom => "zoom",
            MeetingPlatform::GoogleMeet => "google-meet",
            MeetingPlatform::MicrosoftTeams => "microsoft-teams",
        }
    }
}

/// Raw, unfiltered data about a single on-screen window, as returned by
/// `platform::enumerate_windows()`. No matching/interpretation happens here - see
/// `signatures::match_window`.
#[derive(Debug, Clone)]
pub struct RawWindowInfo {
    /// Owning process name (Windows: exe file name) or app/owner name (macOS).
    pub process_or_owner_name: Option<String>,
    /// Window title, when available. On macOS this is `None` when Screen Recording
    /// permission hasn't been granted (see `signatures::degraded_title_access`).
    pub title: Option<String>,
}

/// A meeting window that matched a known signature.
#[derive(Debug, Clone)]
pub struct DetectedMeeting {
    pub platform: MeetingPlatform,
    pub meeting_name: String,
}

/// The meeting a currently-active, auto-started recording is watching, so the detector can
/// notice when it ends and stop the recording. Identified by `(platform, meeting_name)`
/// rather than a raw `WindowId`: some apps (Zoom) replace the pre-join preview window with a
/// distinct in-call window handle carrying the same title once the user clicks "Start", so a
/// handle-based identity would spuriously look like "the meeting ended" mid-join. `None`
/// means "recording is active but wasn't started from an auto-detect notification" - the
/// detector must never touch a manually-started recording.
#[derive(Debug, Clone)]
pub struct TrackedRecording {
    pub platform: MeetingPlatform,
    pub meeting_name: String,
}

/// Shared handle to the currently-tracked auto-started recording: set by the notification
/// module when "Record" is clicked, read/cleared by `detector::monitor_loop`.
pub type TrackedRecordingState = std::sync::Arc<tokio::sync::Mutex<Option<TrackedRecording>>>;
