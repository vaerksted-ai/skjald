//! Sign in with Apple on iPhone and iPad: the native sheet (`CloudAppleSignIn.swift` in
//! `tauri-plugin-recording-session`), asking for the email only, with a fresh random nonce per
//! request. The nonce and its SHA-256 are made natively; this module only turns the result and the
//! errors into what the account code shows.
//!
//! [`sign_in`] blocks until the person finishes the sheet, so call it from `spawn_blocking`.
//! It needs the `com.apple.developer.applesignin` entitlement, which a free Personal Team cannot
//! have: the build then answers [`NOT_AVAILABLE`] and email sign-in is the way in
//! (docs/DEVICE_TESTING.md section 11).

/// The person closed the sheet. Not a failure to report loudly.
pub const CANCELLED: &str = "Sign in was cancelled";
/// This build has no Sign in with Apple capability.
pub const NOT_AVAILABLE: &str = "Sign in with Apple is not available in this build";

/// What Apple returned: the identity token (a JWT) and the raw nonce whose SHA-256 hex is in the
/// token's `nonce` claim. These go to `POST /v1/auth/apple`.
#[derive(Debug, Clone)]
pub struct AppleCredential {
    pub identity_token: String,
    pub raw_nonce: String,
    /// Apple's single-use authorization code, if it sent one. Goes to the service so it can revoke the grant on account deletion.
    pub authorization_code: Option<String>,
}

/// The native rejection code to the sentence the person reads.
pub(crate) fn message_for(code: Option<&str>, message: Option<&str>) -> String {
    match code {
        Some("cancelled") => CANCELLED.to_string(),
        Some("not_available") => NOT_AVAILABLE.to_string(),
        _ => match message.map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => m.to_string(),
            None => "Sign in with Apple did not complete".to_string(),
        },
    }
}

#[cfg(target_os = "ios")]
pub fn sign_in() -> Result<AppleCredential, String> {
    use tauri::plugin::mobile::PluginInvokeError;
    use tauri_plugin_recording_session::RecordingSessionExt;

    let app = crate::cloud_upload_ios::app_handle().ok_or_else(|| "The app is not ready yet".to_string())?;
    match app.recording_session().cloud_apple_sign_in() {
        Ok(reply) => Ok(AppleCredential { identity_token: reply.identity_token, raw_nonce: reply.raw_nonce, authorization_code: reply.authorization_code }),
        Err(PluginInvokeError::InvokeRejected(r)) => Err(message_for(r.code.as_deref(), r.message.as_deref())),
        Err(e) => Err(format!("Sign in with Apple failed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_and_missing_capability_have_their_own_sentences() {
        assert_eq!(message_for(Some("cancelled"), Some("x")), "Sign in was cancelled");
        assert_eq!(message_for(Some("not_available"), None), "Sign in with Apple is not available in this build");
    }

    #[test]
    fn other_failures_keep_the_native_message() {
        assert_eq!(message_for(Some("failed"), Some(" Network down ")), "Network down");
        assert_eq!(message_for(None, None), "Sign in with Apple did not complete");
    }
}
