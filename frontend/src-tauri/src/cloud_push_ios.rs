//! Push and the locked-phone poll for Skjald Cloud on iPhone and iPad.
//!
//! * [`current_token`]: the APNs device token (lowercase hex) and its environment
//!   (`development` | `production`) for `PUT /v1/devices/push`. `None` when this build has no Push
//!   Notifications capability (a free Personal Team), when iOS has not answered yet, or off iOS.
//!   The environment comes from the embedded provisioning profile's `aps-environment`, else
//!   `production` (App Store / TestFlight builds carry no profile).
//! * A push for a finished job reaches the core as the webview/Rust event
//!   [`PUSH_EVENT`] (`cloud-push-received`, payload `{ jobId }`), emitted by `recording_session.rs`
//!   from the native `cloud_push_received` event. Whoever resumes cloud jobs listens to it.
//! * [`configure_background_poll`]: tells the native side what a `BGAppRefreshTask` needs to ask
//!   the service about pending jobs while the phone is locked and to post ONE local notification
//!   "Your meeting is ready" (no meeting text) per finished job. Call it whenever the set of pending
//!   job ids or the session changes: after submit, after a job ends (pass the rest), at sign-in, and
//!   with [`clear_background_poll`] at sign-out. The session token goes to the Keychain
//!   (`AfterFirstUnlock`), never to UserDefaults.
//!
//! Everything here is best effort and silent: without the capability the calls do nothing useful
//! and never fail the caller. iOS decides when a background refresh runs.

/// The event the webview and Rust listeners get when a push says a cloud job finished.
pub const PUSH_EVENT: &str = "cloud-push-received";

/// The webview's copy of a push event.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudPushEvent {
    pub job_id: Option<String>,
}

/// `(token, environment)` when the pair is usable: a non-empty hex token and a known environment.
pub(crate) fn usable_token(token: Option<&str>, environment: &str) -> Option<(String, String)> {
    let token = token?.trim();
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let environment = match environment {
        "development" => "development",
        _ => "production",
    };
    Some((token.to_ascii_lowercase(), environment.to_string()))
}

#[cfg(target_os = "ios")]
pub fn current_token() -> Option<(String, String)> {
    use tauri_plugin_recording_session::RecordingSessionExt;
    let app = crate::cloud_upload_ios::app_handle()?;
    match app.recording_session().cloud_push_status() {
        Ok(status) if status.available => usable_token(status.token.as_deref(), &status.environment),
        Ok(_) => None,
        Err(e) => {
            log::warn!("cloud push: could not read the push token: {e}");
            None
        }
    }
}

#[cfg(not(target_os = "ios"))]
pub fn current_token() -> Option<(String, String)> {
    None
}

/// Hands the native background poll the service address, the session token and the job ids still
/// pending. An empty token or no ids switches the poll off. Never fails the caller.
#[cfg(target_os = "ios")]
pub fn configure_background_poll<I>(base_url: impl AsRef<str>, session_token: impl AsRef<str>, pending_job_ids: I)
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    use tauri_plugin_recording_session::RecordingSessionExt;
    let Some(app) = crate::cloud_upload_ios::app_handle() else { return };
    let ids: Vec<String> = pending_job_ids.into_iter().map(|s| s.as_ref().to_string()).collect();
    if let Err(e) = app.recording_session().cloud_poll_configure(
        base_url.as_ref().trim_end_matches('/').to_string(),
        session_token.as_ref().to_string(),
        ids,
        crate::cloud_client::client_header(),
    ) {
        log::warn!("cloud push: could not configure the background poll: {e}");
    }
}

#[cfg(not(target_os = "ios"))]
pub fn configure_background_poll<I>(_base_url: impl AsRef<str>, _session_token: impl AsRef<str>, _pending_job_ids: I)
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
}

/// Switches the background poll off and forgets the stored token (sign-out, account deletion).
pub fn clear_background_poll() {
    configure_background_poll("", "", Vec::<String>::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hex_token_is_usable_and_lowercased() {
        assert_eq!(usable_token(Some("AB12ef"), "development"), Some(("ab12ef".into(), "development".into())));
    }

    #[test]
    fn unknown_environment_means_production() {
        assert_eq!(usable_token(Some("ab"), "").unwrap().1, "production");
        assert_eq!(usable_token(Some("ab"), "sandbox").unwrap().1, "production");
    }

    #[test]
    fn empty_or_non_hex_tokens_are_not_usable() {
        assert!(usable_token(None, "production").is_none());
        assert!(usable_token(Some("  "), "production").is_none());
        assert!(usable_token(Some("xyz"), "production").is_none());
    }

    #[test]
    fn off_ios_there_is_no_token_and_the_poll_call_is_harmless() {
        #[cfg(not(target_os = "ios"))]
        {
            assert!(current_token().is_none());
            configure_background_poll("https://x", "t", vec!["a".to_string()]);
            configure_background_poll("https://x", "t", &["a"]);
            clear_background_poll();
        }
    }
}
