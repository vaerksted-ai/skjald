//! Session-recording failure reasons — the eight enumerated modes the current
//! stack plausibly surfaces, each mapped to a user-facing string.
//!
//! Enumeration rules (arch spec §4):
//!   - The reason must be observable at the transition site. No post-hoc
//!     inference from logs.
//!   - Raw errors never leak to the UI. `Unknown` is a fallback for unhandled
//!     cases; more than three `Unknown` emissions in real usage means this
//!     enumeration is incomplete — extend the enum, do not lean on `Unknown`.
//!
//! The `snake_case` serialisation is what lands in the `meetings.failure_reason`
//! column and in the `session_terminal` PostHog event; the TypeScript twin at
//! `frontend/src/types/sessionFailure.ts` freezes the identical values so
//! the frontend never invents its own copy.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureReason {
    /// User denied microphone permission at the intent site.
    /// `intended → failed`.
    MicAccessDenied,
    /// Microphone was disconnected or lost during capture.
    /// `capturing → failed`.
    MicAccessLost,
    /// iOS dropped the notification-action handler before the intent could
    /// register a row. `intended → failed`.
    NotificationHandlerDropped,
    /// App cold-start exceeded the tolerance window between the intent and
    /// first audio frame. `intended → failed`.
    AppColdStartTooSlow,
    /// Finalize couldn't write the recording. `finalizing → failed`.
    DiskFull,
    /// Transcription pipeline errored mid-finalize. `finalizing → failed`.
    TranscriptionPipelineError,
    /// iOS terminated the app / background task while capturing.
    /// `capturing → failed`.
    BackgroundTerminated,
    /// **Fallback only** — an unhandled failure surface reached a transition
    /// site. Documented in the enum doc so grep for `Unknown` finds this
    /// caveat: >3 emissions in real usage means we're missing an enum variant.
    Unknown,
}

impl FailureReason {
    /// The exact string stored in `meetings.failure_reason` and emitted in
    /// PostHog payloads (matches `serde(rename_all = "snake_case")`).
    pub const fn as_str(self) -> &'static str {
        match self {
            FailureReason::MicAccessDenied => "mic_access_denied",
            FailureReason::MicAccessLost => "mic_access_lost",
            FailureReason::NotificationHandlerDropped => "notification_handler_dropped",
            FailureReason::AppColdStartTooSlow => "app_cold_start_too_slow",
            FailureReason::DiskFull => "disk_full",
            FailureReason::TranscriptionPipelineError => "transcription_pipeline_error",
            FailureReason::BackgroundTerminated => "background_terminated",
            FailureReason::Unknown => "unknown",
        }
    }

    /// The user-facing string surfaced in the session list row (Beat 2). Copy
    /// is frozen — Designer's Direction C failure treatment consumes these
    /// exact strings. Do not edit without re-approving with Designer.
    pub const fn user_facing(self) -> &'static str {
        match self {
            FailureReason::MicAccessDenied => "Failed — microphone access denied",
            FailureReason::MicAccessLost => "Failed — microphone was disconnected mid-call",
            FailureReason::NotificationHandlerDropped => {
                "Failed — couldn't start recording from notification"
            }
            FailureReason::AppColdStartTooSlow => "Failed — recording didn't start in time",
            FailureReason::DiskFull => "Failed — not enough storage",
            FailureReason::TranscriptionPipelineError => "Failed — transcription couldn't run",
            FailureReason::BackgroundTerminated => "Failed — iOS stopped recording in background",
            FailureReason::Unknown => "Failed — recording error",
        }
    }

    /// All variants, in the declaration order the enum table in the arch
    /// spec §4 uses. Used by tests and by any consumer that needs to iterate.
    pub const ALL: &'static [FailureReason] = &[
        FailureReason::MicAccessDenied,
        FailureReason::MicAccessLost,
        FailureReason::NotificationHandlerDropped,
        FailureReason::AppColdStartTooSlow,
        FailureReason::DiskFull,
        FailureReason::TranscriptionPipelineError,
        FailureReason::BackgroundTerminated,
        FailureReason::Unknown,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake_case_string_matches_serde_round_trip() {
        for variant in FailureReason::ALL {
            let s = variant.as_str();
            let json = serde_json::to_string(variant).unwrap();
            // serde wraps strings in quotes.
            assert_eq!(json, format!("\"{s}\""), "{variant:?} serialises to {s}");
            let back: FailureReason = serde_json::from_str(&json).unwrap();
            assert_eq!(back, *variant);
        }
    }

    #[test]
    fn user_facing_strings_are_the_frozen_table() {
        // Explicit whole-table assertion — any accidental copy edit fails
        // loudly here rather than silently drifting from Designer's spec.
        let table: Vec<(FailureReason, &str, &str)> = vec![
            (
                FailureReason::MicAccessDenied,
                "mic_access_denied",
                "Failed — microphone access denied",
            ),
            (
                FailureReason::MicAccessLost,
                "mic_access_lost",
                "Failed — microphone was disconnected mid-call",
            ),
            (
                FailureReason::NotificationHandlerDropped,
                "notification_handler_dropped",
                "Failed — couldn't start recording from notification",
            ),
            (
                FailureReason::AppColdStartTooSlow,
                "app_cold_start_too_slow",
                "Failed — recording didn't start in time",
            ),
            (
                FailureReason::DiskFull,
                "disk_full",
                "Failed — not enough storage",
            ),
            (
                FailureReason::TranscriptionPipelineError,
                "transcription_pipeline_error",
                "Failed — transcription couldn't run",
            ),
            (
                FailureReason::BackgroundTerminated,
                "background_terminated",
                "Failed — iOS stopped recording in background",
            ),
            (
                FailureReason::Unknown,
                "unknown",
                "Failed — recording error",
            ),
        ];
        for (variant, snake, user) in table {
            assert_eq!(variant.as_str(), snake);
            assert_eq!(variant.user_facing(), user);
        }
    }

    /// If the Rust `as_str` table drifts from the TypeScript
    /// `frontend/src/types/sessionFailure.ts` map, the frontend renders a
    /// stale string. This test reads the TS file and asserts every Rust
    /// variant appears in it. Doing this in Rust (rather than in Vitest)
    /// keeps the failure loud on the CI side that owns the enum.
    #[test]
    fn typescript_twin_stays_in_sync() {
        let ts_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("frontend dir")
            .join("src/types/sessionFailure.ts");
        let ts = std::fs::read_to_string(&ts_path)
            .unwrap_or_else(|e| panic!("read {ts_path:?}: {e}"));
        for variant in FailureReason::ALL {
            let snake = variant.as_str();
            let user = variant.user_facing();
            assert!(
                ts.contains(snake),
                "TS twin missing snake_case value {snake:?}"
            );
            assert!(
                ts.contains(user),
                "TS twin missing user-facing string for {snake:?}: {user:?}"
            );
        }
    }
}
