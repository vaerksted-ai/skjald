use crate::meeting_detector::types::{MeetingPlatform, RawWindowInfo};

/// How a signature recognizes a meeting window from raw OS data.
enum MatchRule {
    /// Native desktop app: owner must match AND the title must look like the dedicated
    /// in-call window, not just the app's persistent main/home window. Every native app
    /// signature so far has needed this - a persistent main/home window that stays open
    /// whenever the app is running (not just during a meeting) turned out to be the norm,
    /// not the exception, for Zoom, Teams, and (via `BrowserTabTitleContains`) Google Meet.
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

/// Bare Teams tab labels - the content left over after stripping the "| Microsoft Teams"
/// suffix from the app's "Meet" tab landing page (the page a user lands on by default when
/// opening Teams, confirmed by direct user report), as opposed to a real meeting subject or
/// the default ad-hoc-meeting name. Known gap: only Danish and English are covered here;
/// other locales' equivalent word isn't without further data.
const TEAMS_NON_MEETING_LABELS: &[&str] = &["møde", "meet", "meeting", "meetings"];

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
        // "Microsoft Teams" app/owner name. Owner alone isn't enough - the main app window
        // stays open (titled bare "Microsoft Teams") whenever the app is running, whether or
        // not a call is active. Joining a call opens a separate, distinctly-titled window
        // ("<context> | Microsoft Teams" - the prefix is localized, e.g. Danish "Møde", but
        // the " | Microsoft Teams" suffix itself is not), confirmed via a live debug-log
        // capture, so requiring that suffix is what distinguishes "in a call" (or any other
        // popped-out window, e.g. a detached chat) from "app is open."
        platform: MeetingPlatform::MicrosoftTeams,
        rule: MatchRule::OwnerAndTitleContains(&["teams"], &["| microsoft teams"]),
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
            MatchRule::OwnerAndTitleContains(substrings, _) => {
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
            MatchRule::OwnerAndTitleContains(owner_substrings, title_substrings) => {
                if !owner_substrings.iter().any(|s| contains_ci(owner, s)) {
                    continue;
                }
                let Some(title) = window.title.as_deref() else {
                    continue;
                };
                if !title_substrings.iter().any(|s| contains_ci(title, s)) {
                    continue;
                }
                if signature.platform == MeetingPlatform::MicrosoftTeams {
                    // Teams pops out several non-meeting window types (chat, calls,
                    // files...) with the same "| Microsoft Teams" suffix, distinguished
                    // only by an extra "<Type> | " segment prepended to the content - e.g.
                    // a chat window titled "Chat | Hilse på (Magnus/Martin) | Microsoft
                    // Teams" vs. a real meeting window's "Møde | Microsoft Teams" or
                    // "Meeting with X | Microsoft Teams" (single segment). Confirmed via a
                    // live debug-log capture showing a chat popout otherwise matching the
                    // same rule as the actual meeting window.
                    if title.matches('|').count() > 1 {
                        continue;
                    }
                    // The "Meet" tab's own landing page carries this exact single-segment
                    // shape too, with no real subject - just the bare tab label. Exclude it.
                    let content = strip_known_suffix(title, signature.platform).trim().to_lowercase();
                    if TEAMS_NON_MEETING_LABELS.contains(&content.as_str()) {
                        continue;
                    }
                }
                return Some(signature.platform);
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
        MeetingPlatform::MicrosoftTeams => &[" | Microsoft Teams"],
        MeetingPlatform::Zoom => &[],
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
