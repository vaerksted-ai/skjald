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
}

/// Platform-native window identity, used for dedup ("have we already notified for this
/// exact window?"). The two variants are intentionally not comparable to each other -
/// only one platform's variant is ever produced/consumed within a single build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowId {
    Windows(isize),
    MacOs(u32),
}

/// Raw, unfiltered data about a single on-screen window, as returned by
/// `platform::enumerate_windows()`. No matching/interpretation happens here - see
/// `signatures::match_window`.
#[derive(Debug, Clone)]
pub struct RawWindowInfo {
    pub window_id: WindowId,
    /// Owning process name (Windows: exe file name) or app/owner name (macOS).
    pub process_or_owner_name: Option<String>,
    /// Window title, when available. On macOS this is `None` when Screen Recording
    /// permission hasn't been granted (see `signatures::degraded_title_access`).
    pub title: Option<String>,
}

/// A meeting window that matched a known signature.
#[derive(Debug, Clone)]
pub struct DetectedMeeting {
    pub window_id: WindowId,
    pub platform: MeetingPlatform,
    pub meeting_name: String,
}
