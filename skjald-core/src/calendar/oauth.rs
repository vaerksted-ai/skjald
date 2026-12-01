//! The parts of Authorization Code + PKCE (RFC 7636) both providers share.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub const HTTP_TIMEOUT_SECS: u64 = 10;

pub struct PkcePair {
    pub verifier: String,
    pub challenge: String,
}

/// A `code_verifier`/`code_challenge` pair (S256).
pub fn generate_pkce_pair() -> PkcePair {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    PkcePair { challenge: challenge_for(&verifier), verifier }
}

pub fn challenge_for(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// An opaque CSRF token for the OAuth `state` parameter.
pub fn generate_csrf_state() -> String {
    let mut bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

#[derive(Debug, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    pub expires_in: i64,
    #[serde(default)]
    pub scope: String,
    /// Present when the request asked for the `openid` scope (Sign in with Google).
    #[serde(default)]
    pub id_token: Option<String>,
}

/// Reads `code`/`state`/`error` out of an OAuth redirect URL and checks the CSRF `state`.
/// `provider` is the name shown in the error ("Google", "Microsoft").
pub fn extract_oauth_code(callback_url: &str, expected_state: &str, provider: &str) -> Result<String, String> {
    let url = url::Url::parse(callback_url)
        .map_err(|e| format!("Failed to parse {provider} OAuth callback URL: {e}"))?;
    let params: HashMap<_, _> = url.query_pairs().into_owned().collect();

    if let Some(err) = params.get("error") {
        return Err(format!("{provider} returned an error: {err}"));
    }
    if params.get("state").map(String::as_str) != Some(expected_state) {
        return Err("OAuth state mismatch -- possible CSRF, please try again".to_string());
    }
    params.get("code").cloned().ok_or_else(|| "Callback missing an authorization code".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_is_the_s256_of_the_verifier() {
        // RFC 7636 appendix B.
        assert_eq!(
            challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let pair = generate_pkce_pair();
        assert_eq!(pair.challenge, challenge_for(&pair.verifier));
        assert_ne!(generate_csrf_state(), generate_csrf_state());
    }

    #[test]
    fn callback_url_yields_the_code_only_with_the_right_state() {
        let url = "skjald://oauth/microsoft?code=abc%20def&state=s1";
        assert_eq!(extract_oauth_code(url, "s1", "Microsoft").unwrap(), "abc def");
        assert!(extract_oauth_code(url, "other", "Microsoft").unwrap_err().contains("state mismatch"));
        assert!(extract_oauth_code("x:/cb?error=access_denied&state=s1", "s1", "Google")
            .unwrap_err()
            .contains("Google returned an error: access_denied"));
        assert!(extract_oauth_code("x:/cb?state=s1", "s1", "Google").unwrap_err().contains("missing"));
    }
}
