//! Sign in to a Skjald account with Google, for a host that shows the browser page itself (the SwiftUI app's
//! `ASWebAuthenticationSession`). Two calls around the sheet, like the calendar's (`calendar::service`):
//! [`begin`] makes the URL, [`complete`] checks the redirect, trades the code for Google's ID token and hands it
//! to the service (`account::sign_in_google`). Identity only (`openid email`): no calendar scope. Offline access is asked for so the refresh token can be kept on the device and revoked when the account is deleted.

use super::account::{self, CloudStatus};
use super::processing::CloudError;
use crate::calendar::{google, oauth, Endpoints};
use chrono::{DateTime, Duration, Utc};
use once_cell::sync::Lazy;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Mutex;

const FLOW_LIFETIME_MINUTES: i64 = 15;

#[derive(Debug, Clone, PartialEq)]
pub struct GoogleSignInRequest {
    /// Pass back to [`complete`].
    pub flow_id: String,
    pub auth_url: String,
    /// The URL scheme the redirect comes back on (`ASWebAuthenticationSession`'s callback scheme).
    pub callback_scheme: String,
}

struct Pending {
    verifier: String,
    state: String,
    nonce: String,
    redirect_uri: String,
    created: DateTime<Utc>,
}

static PENDING: Lazy<Mutex<HashMap<String, Pending>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// Starts a sign-in with the build's Google iOS client id. The redirect is the client's reversed-id scheme.
pub fn begin(client_id: &str, endpoints: &Endpoints) -> Result<GoogleSignInRequest, String> {
    let pkce = oauth::generate_pkce_pair();
    let state = oauth::generate_csrf_state();
    // The service wants at least 8 characters back; two states make 44.
    let nonce = oauth::generate_csrf_state() + &oauth::generate_csrf_state();
    let scheme = google::ios_callback_scheme(client_id);
    let redirect_uri = format!("{scheme}:/oauth2redirect");
    let auth_url = google::build_sign_in_url(endpoints, client_id, &redirect_uri, &pkce.challenge, &state, &nonce)?;
    let flow_id = oauth::generate_csrf_state();
    let now = Utc::now();
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    pending.retain(|_, f| now - f.created < Duration::minutes(FLOW_LIFETIME_MINUTES));
    pending.insert(flow_id.clone(), Pending { verifier: pkce.verifier, state, nonce, redirect_uri, created: now });
    Ok(GoogleSignInRequest { flow_id, auth_url, callback_scheme: scheme })
}

/// Drops a sign-in the person closed.
pub fn cancel(flow_id: &str) {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).remove(flow_id);
}

/// Finishes it with the redirect URL the sheet returned.
pub async fn complete(
    pool: &SqlitePool,
    endpoints: &Endpoints,
    client_id: &str,
    flow_id: &str,
    callback_url: &str,
) -> Result<CloudStatus, CloudError> {
    let flow = PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(flow_id)
        .ok_or_else(|| CloudError::Service("That sign-in has expired. Please try again.".into()))?;
    let code = oauth::extract_oauth_code(callback_url, &flow.state, "Google").map_err(CloudError::Service)?;
    // Google's iOS client type is public (PKCE only): no secret.
    let tokens = google::exchange_code_for_tokens(endpoints, client_id, None, &code, &flow.verifier, &flow.redirect_uri)
        .await
        .map_err(CloudError::Service)?;
    let id_token = tokens
        .id_token
        .ok_or_else(|| CloudError::Service("Google did not return an ID token. Please try again.".into()))?;
    let status = account::sign_in_google(pool, &id_token, &flow.nonce).await?;
    // Kept on this device only, for "Delete account" to revoke. Never sent to the service.
    account::remember_google_refresh_token(pool, tokens.refresh_token.as_deref()).await;
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begin_uses_the_reversed_client_id_scheme_and_identity_scopes() {
        let r = begin("123-abc.apps.googleusercontent.com", &Endpoints::default()).unwrap();
        assert_eq!(r.callback_scheme, "com.googleusercontent.apps.123-abc");
        let url = url::Url::parse(&r.auth_url).unwrap();
        let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(q["scope"], "openid email");
        assert_eq!(q["access_type"], "offline", "a refresh token is what account deletion revokes");
        assert_eq!(q["prompt"], "select_account consent");
        assert_eq!(q["redirect_uri"], "com.googleusercontent.apps.123-abc:/oauth2redirect");
        assert!(q["nonce"].len() >= 8);
        cancel(&r.flow_id);
    }

    #[tokio::test]
    async fn an_unknown_or_cancelled_flow_says_it_expired() {
        let pool = SqlitePool::connect(":memory:").await.unwrap();
        let r = begin("123-abc.apps.googleusercontent.com", &Endpoints::default()).unwrap();
        cancel(&r.flow_id);
        let e = complete(&pool, &Endpoints::default(), "123-abc", &r.flow_id, "x:/y?code=1&state=2").await.unwrap_err();
        assert!(matches!(e, CloudError::Service(m) if m.contains("expired")));
    }

    #[tokio::test]
    async fn a_redirect_with_the_wrong_state_is_refused() {
        let pool = SqlitePool::connect(":memory:").await.unwrap();
        let r = begin("123-abc.apps.googleusercontent.com", &Endpoints::default()).unwrap();
        let e = complete(&pool, &Endpoints::default(), "123-abc", &r.flow_id, "x:/y?code=1&state=wrong").await.unwrap_err();
        assert!(matches!(e, CloudError::Service(m) if m.contains("state mismatch")));
    }
}
