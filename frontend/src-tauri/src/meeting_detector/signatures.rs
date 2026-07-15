use crate::meeting_detector::types::{MeetingPlatform, RawWindowInfo};

/// How a signature recognizes a meeting window from raw OS data.
enum MatchRule {
    /// Native desktop app: match on the owning process/app name alone. Only safe for apps
    /// whose window title reliably distinguishes "in a call" from "just open" - otherwise
    /// prefer `OwnerAndTitleContains`, since the app's persistent main/home window (open
    /// whenever the app is running, not just during a meeting) would also match.
    OwnerContains(&'static [&'static str]),
    /// Native desktop app: owner must match AND the title must look like the dedicated
    /// in-call window, not just the app's persistent main/home window.
    OwnerAndTitleContains(&'static [&'static str], &'static [&'static str]),
    /// Browser-tab-hosted meeting: the owner must be a known browser AND the window
    /// title must contain one of these substrings.
    BrowserTabTitleContains(&'static [&'static str]),
}

struct Signature {
    platform: MeetingPlatform,
    rule: MatchRule,
}

/// Owner/process-name substrings for browsers that can host a Google Meet tab.
const KNOWN_BROWSERS: &[&str] = &["chrome", "msedge", "edge", "safari", "arc", "firefox", "brave"];

/// Order matters: first match wins when multiple signatures could apply to the same window.
const SIGNATURES: &[Signature] = &[
    Signature {
        // Owner alone isn't enough - Zoom's main/home window ("Zoom Workplace") stays open
        // whenever the app is running, whether or not a call is active. "Zoom Meeting" /
        // "Zoom Webinar" is the literal, version-stable title Zoom gives the dedicated
        // in-call window (it never embeds the meeting topic there), so requiring it is what
        // actually distinguishes "in a call" from "app is open."
        platform: MeetingPlatform::Zoom,
        rule: MatchRule::OwnerAndTitleContains(&["zoom"], &["zoom meeting", "zoom webinar"]),
    },
    Signature {
        // Covers both the classic Teams.exe and the new ms-teams.exe client, plus macOS's
        // "Microsoft Teams" app/owner name.
        //
        // NOTE: unlike Zoom/Meet below, this is owner-only and will likely over-fire the
        // same way Zoom did (Teams' main window also stays open outside of calls) - left
        // as-is pending confirmation of Teams' actual in-call window title, since guessing
        // wrong risks breaking detection entirely rather than just over-firing.
        platform: MeetingPlatform::MicrosoftTeams,
        rule: MatchRule::OwnerContains(&["teams"]),
    },
    Signature {
        // "meet - " is the reliable in-call tab-title prefix (Chrome/Edge/etc. show
        // "Meet - <call name/code>" only while actually in a call; the idle homepage tab is
        // just "Meet"/"Google Meet"). Bare "google meet" was dropped - it also matched the
        // idle homepage tab, causing both false-positive notifications and, worse, making
        // end-of-call detection impossible since the tab kept matching after leaving.
        platform: MeetingPlatform::GoogleMeet,
        rule: MatchRule::BrowserTabTitleContains(&["meet - "]),
    },
];

fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

/// True if `window`'s owner/process name matches the given platform's signature, ignoring
/// title entirely. Used only for diagnostic logging around the stop-tracking check, to tell
/// apart "the owning app's window disappeared" from "it's still there but the title/visibility
/// changed" - never used for actual detection/stop decisions.
pub fn owner_matches(window: &RawWindowInfo, platform: MeetingPlatform) -> bool {
    let owner = window.process_or_owner_name.as_deref().unwrap_or("");
    SIGNATURES
        .iter()
        .filter(|s| s.platform == platform)
        .any(|s| match s.rule {
            MatchRule::OwnerContains(substrings) | MatchRule::OwnerAndTitleContains(substrings, _) => {
                substrings.iter().any(|needle| contains_ci(owner, needle))
            }
            MatchRule::BrowserTabTitleContains(_) => KNOWN_BROWSERS.iter().any(|b| contains_ci(owner, b)),
        })
}

/// Matches a single raw window against the known signature table. Pure/unit-testable -
/// no OS calls happen here, only string matching over data `platform::enumerate_windows()`
/// already collected.
pub fn match_window(window: &RawWindowInfo) -> Option<MeetingPlatform> {
    let owner = window.process_or_owner_name.as_deref().unwrap_or("");

    for signature in SIGNATURES {
        match signature.rule {
            MatchRule::OwnerContains(substrings) => {
                if substrings.iter().any(|s| contains_ci(owner, s)) {
                    return Some(signature.platform);
                }
            }
            MatchRule::OwnerAndTitleContains(owner_substrings, title_substrings) => {
                if !owner_substrings.iter().any(|s| contains_ci(owner, s)) {
                    continue;
                }
                let Some(title) = window.title.as_deref() else {
                    continue;
                };
                if title_substrings.iter().any(|s| contains_ci(title, s)) {
                    return Some(signature.platform);
                }
            }
            MatchRule::BrowserTabTitleContains(substrings) => {
                let is_known_browser = KNOWN_BROWSERS.iter().any(|b| contains_ci(owner, b));
                if !is_known_browser {
                    continue;
                }
                let Some(title) = window.title.as_deref() else {
                    continue;
                };
                if substrings.iter().any(|s| contains_ci(title, s)) {
                    return Some(signature.platform);
                }
            }
        }
    }

    None
}

/// Best-effort human-readable meeting name from the window title, falling back to the
/// platform's display name when no usable title is available.
pub fn extract_meeting_name(window: &RawWindowInfo, platform: MeetingPlatform) -> String {
    match window.title.as_deref().map(str::trim) {
        Some(title) if !title.is_empty() => {
            let cleaned = strip_known_suffix(title, platform);
            if cleaned.is_empty() {
                platform.label().to_string()
            } else {
                cleaned.to_string()
            }
        }
        _ => platform.label().to_string(),
    }
}

/// Strips window-chrome noise (browser app-name suffixes, generic Zoom window titles) that
/// would otherwise leak into the pre-filled meeting name.
fn strip_known_suffix(title: &str, platform: MeetingPlatform) -> &str {
    let mut cleaned = title.trim();

    let suffixes: &[&str] = match platform {
        MeetingPlatform::GoogleMeet => &[
            " - Google Chrome",
            " - Microsoft Edge",
            " - Brave",
            " - Safari",
            " - Arc",
        ],
        MeetingPlatform::Zoom | MeetingPlatform::MicrosoftTeams => &[],
    };

    for suffix in suffixes {
        if let Some(stripped) = cleaned.strip_suffix(suffix) {
            cleaned = stripped.trim_end_matches([' ', '-']).trim();
        }
    }

    // Generic Zoom window titles carry no useful meeting-specific info.
    if matches!(platform, MeetingPlatform::Zoom) && (cleaned.eq_ignore_ascii_case("Zoom Meeting") || cleaned.eq_ignore_ascii_case("Zoom Workplace")) {
        return "";
    }

    cleaned
}

/// True when every enumerated window has no title - a strong signal that macOS Screen
/// Recording permission hasn't been granted (`kCGWindowName` is omitted entirely without
/// it), rather than "no windows happened to have titles this cycle." Used by the detector
/// to log a single one-time warning and skip title-dependent Google Meet detection, without
/// ever triggering a fresh permission prompt itself.
pub fn degraded_title_access(windows: &[RawWindowInfo]) -> bool {
    !windows.is_empty() && windows.iter().all(|w| w.title.is_none())
}
