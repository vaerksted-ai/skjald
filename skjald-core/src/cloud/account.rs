//! Skjald Cloud accounts (`cloud/docs/contract-v3.md`): sign in with Apple, Google or an emailed code,
//! the session token, status in words, entitlement and sign out / delete account. Anonymous
//! installs are gone: a subscription and a trial belong to the account.
//!
//! The session token lives in the settings table next to the service URL (`cloud_run::URL_KEY` /
//! `TOKEN_KEY` = `cloud_session_token`, unencrypted like the other keys). `cloud_token_kind` says
//! what it is: "session" (obtained by signing in here) or "static" (a beta key stored with
//! `api_set_cloud_connection`, no account, no quota).
//!
//! A 401 on a session token means the session is over: it is forgotten and the call fails with
//! `CloudError::SignInRequired`. A static key is never cleared by the service's answers.
//!
//! Nothing here blocks Settings: [`status`] never fails, it reports `stale` when the service
//! cannot be reached and shows what it last knew.

use async_trait::async_trait;
use reqwest::{Client, Method, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::time::Duration;

use super::client::{client_builder, fail, network, SessionGuard};
use super::processing::CloudError;
use super::run::{TOKEN_KEY, URL_KEY};
use crate::calendar::endpoints::Endpoints;
use crate::settings::kv::{get_setting, set_setting};

/// "session" when this module obtained the token by signing in, "static" for a pasted beta key.
pub const KIND_KEY: &str = "cloud_token_kind";
/// The last `/v1/me` answer, shown (as stale) while the service cannot be reached.
pub const STATUS_CACHE_KEY: &str = "cloud_status_cache";

/// The refresh token Google sent when this device signed in with Google. Kept here only so "Delete account" can
/// revoke it; the service never sees it. Empty when the person did not sign in with Google on this device, or
/// signed in before this existed.
pub const GOOGLE_REFRESH_KEY: &str = "cloud_google_refresh_token";

pub const KIND_SESSION: &str = "session";
pub const KIND_STATIC: &str = "static";

/// The service a release talks to, fixed at build time with `SKJALD_CLOUD_URL=https://...`.
/// A build that does not set it talks to production, so Cloud is always on and a local build can sign in.
/// `SKJALD_CLOUD_URL=` (set, but empty) builds with no address; the `cloud_url` setting then decides.
pub const DEFAULT_SERVICE_URL: &str = match option_env!("SKJALD_CLOUD_URL") {
    Some(u) => u,
    None => "https://cloud.skjald.app",
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// What the person is told on a platform that has no Apple sign-in.
pub const APPLE_SIGN_IN_UNAVAILABLE: &str = "Sign in with Apple is available on iPhone and iPad.";

fn http() -> Client {
    client_builder().connect_timeout(Duration::from_secs(10)).build().expect("reqwest client")
}

/// The `cloud_url` override, else the build's default; `None` when neither is set.
pub async fn service_url(pool: &SqlitePool) -> Option<String> {
    let stored = get_setting(pool, URL_KEY).await.unwrap_or_default();
    let url = if stored.trim().is_empty() { DEFAULT_SERVICE_URL } else { stored.trim() };
    let url = url.trim_end_matches('/');
    (!url.is_empty()).then(|| url.to_string())
}

pub async fn stored_token(pool: &SqlitePool) -> Option<String> {
    get_setting(pool, TOKEN_KEY).await.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

pub async fn token_kind(pool: &SqlitePool) -> Option<String> {
    get_setting(pool, KIND_KEY).await.filter(|k| !k.is_empty())
}

/// What the contract calls the platform. Only Apple platforms have Cloud.
pub fn platform_name() -> Option<&'static str> {
    if cfg!(target_os = "ios") {
        Some("ios")
    } else if cfg!(target_os = "macos") {
        Some("macos")
    } else if cfg!(target_os = "windows") {
        Some("windows")
    } else if cfg!(target_os = "linux") {
        Some("linux")
    } else {
        None
    }
}

// --- Calls to the service -------------------------------------------------------------

/// A call with the session token (`authed`) or without (sign-in routes). No token at all is
/// `SignInRequired`. A 401 on a session token forgets it before the answer is returned.
async fn send(pool: &SqlitePool, method: Method, path: &str, body: Option<&Value>, authed: bool) -> Result<Response, CloudError> {
    let base = service_url(pool).await.ok_or(CloudError::NotAvailable)?;
    let token = if authed { Some(stored_token(pool).await.ok_or(CloudError::SignInRequired)?) } else { None };
    let mut rb = http().request(method, format!("{base}{path}")).timeout(REQUEST_TIMEOUT);
    if let Some(t) = &token {
        rb = rb.bearer_auth(t);
    }
    if let Some(b) = body {
        rb = rb.json(b);
    }
    let res = rb.send().await.map_err(network)?;
    if authed && res.status() == StatusCode::UNAUTHORIZED && token_kind(pool).await.as_deref() == Some(KIND_SESSION) {
        log::warn!("cloud: the service refused the session token, signing out on this device");
        let _ = clear_session(pool).await;
    }
    Ok(res)
}

/// A GET with the session token for a large file (a model): no overall timeout, so a long download is not cut
/// at 20 s (the caller watches for a stall), and `Range: bytes=N-` when resuming. Like [`send`], a 401 on a
/// session token signs the device out before the answer is returned.
pub async fn get_authed(pool: &SqlitePool, path: &str, resume_from: Option<u64>) -> Result<Response, CloudError> {
    let base = service_url(pool).await.ok_or(CloudError::NotAvailable)?;
    let token = stored_token(pool).await.ok_or(CloudError::SignInRequired)?;
    let client = client_builder().connect_timeout(Duration::from_secs(10)).build().expect("reqwest client");
    let mut rb = client.get(format!("{base}{path}")).bearer_auth(&token);
    if let Some(from) = resume_from.filter(|f| *f > 0) {
        rb = rb.header("Range", format!("bytes={from}-"));
    }
    let res = rb.send().await.map_err(network)?;
    if res.status() == StatusCode::UNAUTHORIZED && token_kind(pool).await.as_deref() == Some(KIND_SESSION) {
        log::warn!("cloud: the service refused the session token, signing out on this device");
        let _ = clear_session(pool).await;
    }
    Ok(res)
}

/// Clears the session when the job processor's calls are refused with 401.
pub struct AccountGuard {
    pub pool: SqlitePool,
}

#[async_trait]
impl SessionGuard for AccountGuard {
    async fn token_refused(&self) {
        if token_kind(&self.pool).await.as_deref() == Some(KIND_SESSION) {
            let _ = clear_session(&self.pool).await;
        }
    }
}

// --- Status ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Account {
    pub email: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tier {
    pub id: String,
    pub name: String,
    pub words_per_period: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Subscription {
    pub status: String,
    pub expires_at: Option<String>,
    pub will_renew: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub words: f64,
    pub limit_words: f64,
    pub period_start: Option<String>,
    pub period_end: Option<String>,
}

/// The organization whose contract pays for this account (`/v1/me` `organization`); None for everyone else.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Organization {
    pub name: String,
    /// ISO 8601; None for an open-ended contract.
    pub contract_end: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CloudStatus {
    pub signed_in: bool,
    pub account: Option<Account>,
    pub tier: Option<Tier>,
    pub subscription: Option<Subscription>,
    pub usage: Option<Usage>,
    pub trial_words_left: Option<f64>,
    /// Set when an organization's contract covers this account: there is nothing to buy or cancel.
    pub organization: Option<Organization>,
    /// The UUID the app hands StoreKit (`purchase(options: [.appAccountToken(..)])`).
    pub app_account_token: Option<String>,
    /// The numbers are the last ones the service gave; it could not be reached now.
    pub stale: bool,
    /// A plain sentence for the row when something is wrong.
    pub error: Option<String>,
    /// Where this install talks to: the override, else the build's default. For the developer panel.
    pub service_url: Option<String>,
    /// "session", or "static" for a beta key someone pasted.
    pub token_kind: Option<String>,
}

impl CloudStatus {
    fn signed_out(error: Option<String>) -> Self {
        Self { error, ..Default::default() }
    }

    /// A beta key: the service has no account to describe (`/v1/me` answers 403), the key is not
    /// subject to a plan or quota, and the app treats it as being on the cloud plan, with no usage.
    fn beta_key() -> Self {
        Self {
            signed_in: true,
            tier: Some(Tier { id: "beta".into(), name: "Beta key".into(), words_per_period: 0.0 }),
            ..Default::default()
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct MeAccount {
    email: Option<String>,
    app_account_token: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Trial {
    words_left: f64,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Me {
    account: Option<MeAccount>,
    tier: Option<Tier>,
    subscription: Option<Subscription>,
    usage: Option<Usage>,
    trial: Option<Trial>,
    organization: Option<Organization>,
}

fn status_from(me: Me) -> CloudStatus {
    let account = me.account.unwrap_or_default();
    CloudStatus {
        signed_in: true,
        account: Some(Account { email: account.email }),
        tier: me.tier,
        subscription: me.subscription,
        usage: me.usage,
        trial_words_left: me.trial.map(|t| t.words_left),
        organization: me.organization,
        app_account_token: account.app_account_token,
        ..Default::default()
    }
}

async fn stale_status(pool: &SqlitePool, error: Option<String>) -> CloudStatus {
    let cached = get_setting(pool, STATUS_CACHE_KEY).await.and_then(|s| serde_json::from_str::<CloudStatus>(&s).ok());
    let mut s = cached.unwrap_or_default();
    s.signed_in = true;
    s.stale = true;
    s.error = error;
    s
}

/// `GET /v1/me`, never an error: a service that cannot be reached is signed in and `stale`, with
/// what was last known. No token, or a session the service refused, is signed out.
pub async fn status(pool: &SqlitePool) -> CloudStatus {
    let mut s = status_inner(pool).await;
    s.service_url = service_url(pool).await;
    s.token_kind = token_kind(pool).await.filter(|_| s.signed_in);
    s
}

async fn status_inner(pool: &SqlitePool) -> CloudStatus {
    if stored_token(pool).await.is_none() {
        return CloudStatus::signed_out(None);
    }
    let is_beta_key = token_kind(pool).await.as_deref() == Some(KIND_STATIC);
    match send(pool, Method::GET, "/v1/me", None, true).await {
        // The service answers a beta key on /v1/me with 403 (no account to describe). The key
        // itself is fine: an unknown or revoked one is a 401, handled below.
        Ok(res) if is_beta_key && res.status() == StatusCode::FORBIDDEN => CloudStatus::beta_key(),
        Ok(res) if res.status().is_success() => match res.json::<Me>().await {
            Ok(me) => {
                let s = status_from(me);
                if let Ok(json) = serde_json::to_string(&s) {
                    let _ = set_setting(pool, STATUS_CACHE_KEY, &json).await;
                }
                s
            }
            Err(e) => stale_status(pool, Some(format!("Unexpected answer: {e}"))).await,
        },
        Ok(res) => match fail(res).await {
            CloudError::SignInRequired => CloudStatus::signed_out(Some(CloudError::SignInRequired.to_string())),
            e => stale_status(pool, Some(e.to_string())).await,
        },
        Err(CloudError::SignInRequired) | Err(CloudError::NotAvailable) => CloudStatus::signed_out(None),
        Err(e) => stale_status(pool, Some(e.to_string())).await,
    }
}

// --- Signing in -----------------------------------------------------------------------

/// Stores the `{token, account}` a sign-in route answered, as the session.
async fn store_session(pool: &SqlitePool, res: Response) -> Result<(), CloudError> {
    let v = res.json::<Value>().await.map_err(|e| CloudError::Service(format!("Unexpected answer: {e}")))?;
    let token = v.get("token").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or_else(|| CloudError::Service("Unexpected answer: no token".into()))?;
    let stored = async {
        set_setting(pool, TOKEN_KEY, token).await?;
        set_setting(pool, KIND_KEY, KIND_SESSION).await?;
        set_setting(pool, STATUS_CACHE_KEY, "").await
    }
    .await;
    stored.map_err(|e| CloudError::Service(format!("Could not save the sign-in: {e}")))
}

/// A refused sign-in: 401 is "that did not check out", not "your session ended".
async fn sign_in_failure(res: Response, refused: &str) -> CloudError {
    if res.status() == StatusCode::UNAUTHORIZED {
        return CloudError::Service(refused.to_string());
    }
    fail(res).await
}

/// After a sign-in: hand the service this device's push token (iOS, if the system gave one).
/// Best effort; nothing else is called here.
async fn register_push_token(pool: &SqlitePool) {
    if let Some((token, environment)) = super::seams::push_token() {
        let body = json!({ "platform": "ios", "token": token, "environment": environment });
        if let Err(e) = send(pool, Method::PUT, "/v1/devices/push", Some(&body), true).await {
            log::warn!("cloud: could not register the push token: {e}");
        }
    }
}

/// For a token iOS hands over after the person already signed in (it arrives asynchronously, often
/// a moment after launch, and `finish_sign_in` only sends the token it has by then). Registers it
/// when there is an account session; a pasted beta key has no account to bind a device to.
pub async fn register_push_token_now(pool: &SqlitePool) {
    if token_kind(pool).await.as_deref() == Some(KIND_SESSION) {
        register_push_token(pool).await;
    }
}

async fn finish_sign_in(pool: &SqlitePool, res: Response, refused: &str) -> Result<CloudStatus, CloudError> {
    if !res.status().is_success() {
        return Err(sign_in_failure(res, refused).await);
    }
    store_session(pool, res).await?;
    register_push_token(pool).await;
    Ok(status(pool).await)
}

/// The `POST /v1/auth/apple` body. `authorizationCode` is left out when Apple sent none.
fn apple_sign_in_body(identity_token: &str, raw_nonce: &str, authorization_code: Option<&str>, platform: &str) -> Value {
    let mut body = json!({ "identityToken": identity_token, "rawNonce": raw_nonce, "platform": platform, "appVersion": env!("CARGO_PKG_VERSION") });
    if let Some(code) = authorization_code.map(str::trim).filter(|c| !c.is_empty()) {
        body["authorizationCode"] = json!(code);
    }
    body
}

/// `POST /v1/billing/checkout`: the address of a Stripe Checkout page for `tier` ("cloud39" or "cloud79"), to open in
/// the browser. This is how a Mac, Windows or Linux install buys a plan (the iPhone uses the App Store). The service
/// finds the price, collects the address for Danish VAT and records the subscription when Stripe tells it.
pub async fn checkout_url(pool: &SqlitePool, tier: &str) -> Result<String, CloudError> {
    let res = send(pool, Method::POST, "/v1/billing/checkout", Some(&json!({ "tier": tier })), true).await?;
    page_url(res).await
}

/// What a card plan costs, as the service reads it from Stripe: `amount` in the currency's smallest unit, VAT included.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardPrice {
    pub tier: String,
    pub amount: i64,
    pub currency: String,
    pub interval: String,
}

/// `GET /v1/billing/prices`: the card prices, so the plan list can show them. Needs no sign-in. An error here only means the
/// list is shown without prices.
pub async fn card_prices(pool: &SqlitePool) -> Result<Vec<CardPrice>, CloudError> {
    let res = send(pool, Method::GET, "/v1/billing/prices", None, false).await?;
    if !res.status().is_success() {
        return Err(fail(res).await);
    }
    #[derive(Deserialize)]
    struct Prices {
        prices: Vec<CardPrice>,
    }
    Ok(res.json::<Prices>().await.map_err(network)?.prices)
}

/// `POST /v1/billing/portal`: the address of Stripe's page for managing the card subscription (cancel, change card,
/// invoices). 404 from the service when the plan was not bought by card.
pub async fn portal_url(pool: &SqlitePool) -> Result<String, CloudError> {
    let res = send(pool, Method::POST, "/v1/billing/portal", None, true).await?;
    page_url(res).await
}

async fn page_url(res: Response) -> Result<String, CloudError> {
    if !res.status().is_success() {
        return Err(fail(res).await);
    }
    #[derive(Deserialize)]
    struct Page {
        url: String,
    }
    let page: Page = res.json().await.map_err(network)?;
    openable_payment_page(&page.url).ok_or_else(|| CloudError::Service("The service sent an address that cannot be opened.".to_string()))
}

/// Only an https page on stripe.com is opened from here: the address comes from a server, and the app then hands it to
/// the system browser.
fn openable_payment_page(raw: &str) -> Option<String> {
    let url = reqwest::Url::parse(raw.trim()).ok()?;
    let host = url.host_str()?;
    (url.scheme() == "https" && (host == "stripe.com" || host.ends_with(".stripe.com"))).then(|| url.to_string())
}

/// `POST /v1/auth/apple` with the credential the iPhone's native sign-in produced.
pub async fn sign_in_apple(pool: &SqlitePool, identity_token: &str, raw_nonce: &str, authorization_code: Option<&str>) -> Result<CloudStatus, CloudError> {
    let platform = platform_name().ok_or(CloudError::NotAvailable)?;
    let body = apple_sign_in_body(identity_token, raw_nonce, authorization_code, platform);
    let res = send(pool, Method::POST, "/v1/auth/apple", Some(&body), false).await?;
    finish_sign_in(pool, res, "Apple did not accept this sign-in. Try again.").await
}

/// `POST /v1/auth/google` with the ID token Google's OAuth flow returned and the raw nonce that flow was started with.
pub async fn sign_in_google(pool: &SqlitePool, id_token: &str, raw_nonce: &str) -> Result<CloudStatus, CloudError> {
    let platform = platform_name().ok_or(CloudError::NotAvailable)?;
    let body = json!({ "idToken": id_token, "rawNonce": raw_nonce, "platform": platform, "appVersion": env!("CARGO_PKG_VERSION") });
    let res = send(pool, Method::POST, "/v1/auth/google", Some(&body), false).await?;
    finish_sign_in(pool, res, "Google did not accept this sign-in. Try again.").await
}

/// Keeps the refresh token a Google sign-in returned (or forgets the old one when there is none), so account deletion can
/// revoke it. Call it after `sign_in_google` succeeds. A failure to save is logged: the sign-in itself stands.
pub async fn remember_google_refresh_token(pool: &SqlitePool, refresh_token: Option<&str>) {
    let token = refresh_token.map(str::trim).unwrap_or("");
    if let Err(e) = set_setting(pool, GOOGLE_REFRESH_KEY, token).await {
        log::warn!("cloud: could not keep the Google key for deleting the account: {e}");
    }
}

/// `POST /v1/auth/email/start`: the service emails a six-digit code and always answers 202.
pub async fn email_start(pool: &SqlitePool, email: &str) -> Result<(), CloudError> {
    let email = email.trim();
    if !email.contains('@') || email.len() < 3 {
        return Err(CloudError::Service("Enter your email address.".into()));
    }
    let res = send(pool, Method::POST, "/v1/auth/email/start", Some(&json!({ "email": email })), false).await?;
    if res.status().is_success() {
        Ok(())
    } else {
        Err(fail(res).await)
    }
}

/// `POST /v1/auth/email/verify`.
pub async fn email_verify(pool: &SqlitePool, email: &str, code: &str) -> Result<CloudStatus, CloudError> {
    let platform = platform_name().ok_or(CloudError::NotAvailable)?;
    let body = json!({ "email": email.trim(), "code": code.trim(), "platform": platform, "appVersion": env!("CARGO_PKG_VERSION") });
    let res = send(pool, Method::POST, "/v1/auth/email/verify", Some(&body), false).await?;
    finish_sign_in(pool, res, "That code is not right, or it has expired.").await
}

/// Developer sign-in (`POST /v1/auth/dev`): only a service run with `DEV_LOGIN=1` answers.
pub async fn dev_sign_in(pool: &SqlitePool, email: &str) -> Result<CloudStatus, CloudError> {
    let res = send(pool, Method::POST, "/v1/auth/dev", Some(&json!({ "email": email.trim() })), false).await?;
    if res.status() == StatusCode::NOT_FOUND {
        return Err(CloudError::Service("This service does not allow developer sign-in.".into()));
    }
    finish_sign_in(pool, res, "The service refused the developer sign-in.").await
}

// --- Entitlement ----------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntitlementResult {
    /// The tier id ("personal", "business", ...), absent when the service named none.
    pub tier: Option<String>,
    pub expires_at: Option<String>,
}

/// `PUT /v1/entitlements/apple` with the StoreKit 2 JWS; binds the purchase to the signed-in account.
pub async fn register_entitlement(pool: &SqlitePool, signed_transaction: &str) -> Result<EntitlementResult, CloudError> {
    let res = send(pool, Method::PUT, "/v1/entitlements/apple", Some(&json!({ "signedTransaction": signed_transaction })), true).await?;
    match res.status() {
        s if s.is_success() => {
            let v = res.json::<Value>().await.map_err(|e| CloudError::Service(format!("Unexpected answer: {e}")))?;
            // The plan changed: what was cached no longer says so.
            let _ = set_setting(pool, STATUS_CACHE_KEY, "").await;
            let tier = match v.get("tier") {
                Some(Value::String(s)) => Some(s.clone()),
                Some(t) => t.get("id").and_then(Value::as_str).map(str::to_string),
                None => None,
            };
            Ok(EntitlementResult { tier, expires_at: v.get("expiresAt").and_then(Value::as_str).map(str::to_string) })
        }
        StatusCode::UNPROCESSABLE_ENTITY => Err(CloudError::Service("This purchase could not be verified.".into())),
        StatusCode::CONFLICT => Err(CloudError::Service("This subscription is already in use on another account.".into())),
        _ => Err(fail(res).await),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopupResult {
    /// Hours the purchase is worth (a pack).
    pub hours: u32,
    /// False when the service already had this purchase (it was sent before): nothing more was added.
    pub credited: bool,
}

/// `PUT /v1/topups/apple` with the StoreKit 2 JWS of a bought top-up (a consumable): the service puts the hours on the
/// signed-in account's balance, once per purchase. The caller finishes the purchase only after an `Ok`.
pub async fn register_topup(pool: &SqlitePool, signed_transaction: &str) -> Result<TopupResult, CloudError> {
    let res = send(pool, Method::PUT, "/v1/topups/apple", Some(&json!({ "signedTransaction": signed_transaction })), true).await?;
    match res.status() {
        s if s.is_success() => {
            let v = res.json::<Value>().await.map_err(|e| CloudError::Service(format!("Unexpected answer: {e}")))?;
            // The balance changed: what was cached no longer says so.
            let _ = set_setting(pool, STATUS_CACHE_KEY, "").await;
            Ok(TopupResult {
                hours: v.get("hours").and_then(Value::as_u64).unwrap_or(0) as u32,
                credited: v.get("credited").and_then(Value::as_bool).unwrap_or(true),
            })
        }
        StatusCode::UNPROCESSABLE_ENTITY => Err(CloudError::Service("This purchase could not be verified.".into())),
        StatusCode::CONFLICT => Err(CloudError::Service("This purchase was made by another account.".into())),
        _ => Err(fail(res).await),
    }
}

// --- Sign out, delete -----------------------------------------------------------------

/// Signs out: asks the service to end this session (best effort) and always forgets it here.
pub async fn sign_out(pool: &SqlitePool) {
    if token_kind(pool).await.as_deref() == Some(KIND_SESSION) {
        if let Err(e) = send(pool, Method::POST, "/v1/auth/logout", None, true).await {
            log::info!("cloud: could not tell the service about the sign-out: {e}");
        }
    }
    let _ = clear_session(pool).await;
    // Signing out is a person leaving: the Google key (kept only for deleting the account) goes with the session.
    let _ = set_setting(pool, GOOGLE_REFRESH_KEY, "").await;
    // Sync pauses ("sign in to continue"); nothing is deleted. Does nothing unless sync was on.
    crate::sync::note_signed_out(pool).await;
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteAccountResult {
    /// The service confirmed it erased the account.
    pub service_deleted: bool,
    /// Set when `service_deleted` is false: why, in a sentence.
    pub message: Option<String>,
}

/// Asks the service to erase the account (`DELETE /v1/accounts/me`), then forgets the session. If
/// the service cannot be asked, the session is forgotten anyway and the result says its copy remains.
///
/// If this device holds a Google refresh token (`remember_google_refresh_token`), it is revoked at Google too, so Skjald
/// disappears from the person's Google account. Best effort, like Apple's on the service: a failure is logged and the
/// deletion result is unchanged. That revoke also ends any calendar connection made with the same Google account.
pub async fn delete_account(pool: &SqlitePool) -> DeleteAccountResult {
    delete_account_with(pool, &Endpoints::default()).await
}

async fn delete_account_with(pool: &SqlitePool, endpoints: &Endpoints) -> DeleteAccountResult {
    let google_key = get_setting(pool, GOOGLE_REFRESH_KEY).await.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
    let result = if stored_token(pool).await.is_none() {
        DeleteAccountResult { service_deleted: false, message: Some("You were not signed in.".into()) }
    } else if token_kind(pool).await.as_deref() != Some(KIND_SESSION) {
        DeleteAccountResult { service_deleted: false, message: Some("A shared key has no account on the service.".into()) }
    } else {
        match send(pool, Method::DELETE, "/v1/accounts/me", None, true).await {
            Ok(res) if res.status().is_success() => DeleteAccountResult { service_deleted: true, message: None },
            Ok(res) if res.status() == StatusCode::UNAUTHORIZED => DeleteAccountResult {
                service_deleted: false,
                message: Some("You were signed out, so the account could not be deleted. Sign in and try again.".into()),
            },
            Ok(res) => {
                let e = fail(res).await;
                DeleteAccountResult { service_deleted: false, message: Some(format!("The service did not delete the account ({e}). You were signed out on this device.")) }
            }
            Err(e) => DeleteAccountResult {
                service_deleted: false,
                message: Some(format!("{e} The service's copy of the account was not deleted; you were signed out on this device.")),
            },
        }
    };
    let _ = clear_session(pool).await;
    let _ = set_setting(pool, GOOGLE_REFRESH_KEY, "").await;
    if let Some(key) = google_key {
        if let Err(e) = crate::calendar::google::revoke_token(endpoints, &key).await {
            log::info!("cloud: could not revoke Skjald's access at Google: {e}");
        }
    }
    // The service erased the account's synced data: stop syncing here and keep the local data. Does
    // nothing at all unless sync was on.
    crate::sync::stop_after_account_deleted(pool).await;
    result
}

/// Forgets the session (token, kind, cached status); the service address stays.
pub async fn clear_session(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    for key in [TOKEN_KEY, KIND_KEY, STATUS_CACHE_KEY] {
        set_setting(pool, key, "").await?;
    }
    Ok(())
}

/// Clears everything this device holds about the connection, the service address too.
pub async fn clear_local(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    clear_session(pool).await?;
    set_setting(pool, GOOGLE_REFRESH_KEY, "").await?;
    set_setting(pool, URL_KEY, "").await
}

/// A token the person supplied (a beta key): never cleared by the service's answers.
pub async fn store_static_key(pool: &SqlitePool, url: &str, token: &str) -> Result<(), sqlx::Error> {
    set_setting(pool, URL_KEY, url).await?;
    set_setting(pool, TOKEN_KEY, token).await?;
    set_setting(pool, KIND_KEY, KIND_STATIC).await?;
    set_setting(pool, STATUS_CACHE_KEY, "").await
}

/// A service address the app may send audio and a token to: https, or http only to this
/// machine (a service run for development). The host is parsed, not prefix-matched:
/// `http://localhost.example.com` is not this machine.
pub fn validate_service_url(raw: &str) -> Result<String, String> {
    const MESSAGE: &str = "The service address must start with https:// (http:// is only allowed for localhost).";
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| MESSAGE.to_string())?;
    let local = matches!(url.host_str(), Some("localhost") | Some("127.0.0.1") | Some("[::1]"));
    match url.scheme() {
        "https" if url.host_str().is_some() => {}
        "http" if local => {}
        _ => return Err(MESSAGE.to_string()),
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

/// Points the app at a service (an empty address goes back to the build's default). A token
/// belongs to the service that issued it, so changing the address forgets it: it must never be
/// sent somewhere else.
pub async fn set_service_url(pool: &SqlitePool, raw: &str) -> Result<(), String> {
    let new = if raw.trim().is_empty() { String::new() } else { validate_service_url(raw)? };
    let before = service_url(pool).await.unwrap_or_default();
    set_setting(pool, URL_KEY, &new).await.map_err(|e| e.to_string())?;
    let after = service_url(pool).await.unwrap_or_default();
    if before != after {
        clear_session(pool).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_stripe_https_page_is_opened() {
        assert!(super::openable_payment_page("https://checkout.stripe.com/c/pay/cs_live_abc").is_some());
        assert!(super::openable_payment_page("https://billing.stripe.com/p/session/x").is_some());
        assert!(super::openable_payment_page("http://checkout.stripe.com/x").is_none());
        assert!(super::openable_payment_page("https://stripe.com.evil.test/x").is_none());
        assert!(super::openable_payment_page("https://evilstripe.com/x").is_none());
        assert!(super::openable_payment_page("file:///etc/passwd").is_none());
        assert!(super::openable_payment_page("javascript:alert(1)").is_none());
        assert!(super::openable_payment_page("not a url").is_none());
    }

    use super::*;
    use crate::test_support::test_pool;
    use axum::{
        extract::State as AxState,
        http::{HeaderMap, StatusCode as Code},
        routing::{delete, get, post, put},
        Json, Router,
    };
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Svc {
        valid: HashSet<String>,
        sessions: usize,
        logouts: usize,
        deleted: bool,
        entitlement: u16,
        push: Vec<Value>,
        /// Every request's `X-Skjald-Client`, `None` when missing.
        clients: Vec<Option<String>>,
        me_tier: bool,
    }
    type Shared = Arc<Mutex<Svc>>;

    fn bearer(h: &HeaderMap) -> String {
        h.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").trim_start_matches("Bearer ").to_string()
    }

    fn note(s: &Shared, h: &HeaderMap) {
        s.lock().unwrap().clients.push(h.get("x-skjald-client").and_then(|v| v.to_str().ok()).map(str::to_string));
    }

    fn new_session(s: &Shared) -> Value {
        let mut g = s.lock().unwrap();
        g.sessions += 1;
        let token = format!("sess-{}", g.sessions);
        g.valid.insert(token.clone());
        json!({"token": token, "account": {"id":"a1","email":"ann@example.com","appAccountToken":"11111111-1111-4111-8111-111111111111"}})
    }

    async fn serve() -> (String, Shared) {
        let svc: Shared = Arc::new(Mutex::new(Svc { entitlement: 200, me_tier: true, ..Default::default() }));
        svc.lock().unwrap().valid.insert("beta-key".into());
        let app = Router::new()
            .route(
                "/v1/auth/apple",
                post(|AxState(s): AxState<Shared>, h: HeaderMap, Json(b): Json<Value>| async move {
                    note(&s, &h);
                    assert!(b["platform"].is_string() && b["appVersion"].is_string());
                    if b["identityToken"] != "apple-jwt" || b["rawNonce"] != "nonce" {
                        return (Code::UNAUTHORIZED, Json(json!({"error":"bad token"})));
                    }
                    // The test's good token always comes with a code; "forged" has none.
                    assert_eq!(b["authorizationCode"], "auth-code");
                    (Code::OK, Json(new_session(&s)))
                }),
            )
            .route(
                "/v1/auth/google",
                post(|AxState(s): AxState<Shared>, h: HeaderMap, Json(b): Json<Value>| async move {
                    note(&s, &h);
                    assert!(b["platform"].is_string() && b["appVersion"].is_string());
                    if b["idToken"] != "google-jwt" || b["rawNonce"] != "nonce" {
                        return (Code::UNAUTHORIZED, Json(json!({"error":"bad token"})));
                    }
                    (Code::OK, Json(new_session(&s)))
                }),
            )
            .route(
                "/v1/auth/email/start",
                post(|AxState(s): AxState<Shared>, h: HeaderMap, Json(b): Json<Value>| async move {
                    note(&s, &h);
                    assert_eq!(b["email"], "ann@example.com");
                    Code::ACCEPTED
                }),
            )
            .route(
                "/v1/auth/email/verify",
                post(|AxState(s): AxState<Shared>, h: HeaderMap, Json(b): Json<Value>| async move {
                    note(&s, &h);
                    assert!(b["platform"].is_string() && b["appVersion"].is_string());
                    if b["code"] != "123456" {
                        return (Code::UNAUTHORIZED, Json(json!({"error":"wrong code"})));
                    }
                    (Code::OK, Json(new_session(&s)))
                }),
            )
            .route(
                "/v1/auth/dev",
                post(|AxState(s): AxState<Shared>, h: HeaderMap, Json(b): Json<Value>| async move {
                    note(&s, &h);
                    assert_eq!(b["email"], "dev@example.com");
                    (Code::OK, Json(new_session(&s)))
                }),
            )
            .route(
                "/v1/auth/logout",
                post(|AxState(s): AxState<Shared>, h: HeaderMap| async move {
                    note(&s, &h);
                    let mut g = s.lock().unwrap();
                    g.logouts += 1;
                    let t = bearer(&h);
                    g.valid.remove(&t);
                    Code::NO_CONTENT
                }),
            )
            .route(
                "/v1/accounts/me",
                delete(|AxState(s): AxState<Shared>, h: HeaderMap| async move {
                    note(&s, &h);
                    let mut g = s.lock().unwrap();
                    if !g.valid.contains(&bearer(&h)) {
                        return Code::UNAUTHORIZED;
                    }
                    g.deleted = true;
                    Code::NO_CONTENT
                }),
            )
            .route(
                "/v1/me",
                get(|AxState(s): AxState<Shared>, h: HeaderMap| async move {
                    note(&s, &h);
                    if !s.lock().unwrap().valid.contains(&bearer(&h)) {
                        return (Code::UNAUTHORIZED, Json(json!({"error":"Unauthorized"})));
                    }
                    // The service has no account to describe for a static key.
                    if bearer(&h) == "beta-key" {
                        return (Code::FORBIDDEN, Json(json!({"error":"A shared key has no account."})));
                    }
                    let tier = s.lock().unwrap().me_tier;
                    (
                        Code::OK,
                        Json(json!({
                            "account": {"id":"a1","email":"ann@example.com","appAccountToken":"11111111-1111-4111-8111-111111111111"},
                            "tier": if tier { json!({"id":"personal","name":"Personal Cloud","wordsPerPeriod":100000}) } else { Value::Null },
                            "subscription": if tier { json!({"status":"active","expiresAt":"2026-11-01T00:00:00Z","willRenew":true,"source":"apple"}) } else { Value::Null },
                            "usage": {"words":1200,"limitWords":100000,"periodStart":"2026-10-01T00:00:00Z","periodEnd":"2026-11-01T00:00:00Z"},
                            "trial": if tier { Value::Null } else { json!({"wordsLeft":8800}) },
                        })),
                    )
                }),
            )
            .route(
                "/v1/entitlements/apple",
                put(|AxState(s): AxState<Shared>, h: HeaderMap, Json(b): Json<Value>| async move {
                    note(&s, &h);
                    let g = s.lock().unwrap();
                    if !g.valid.contains(&bearer(&h)) {
                        return (Code::UNAUTHORIZED, Json(json!({"error":"Unauthorized"})));
                    }
                    assert_eq!(b["signedTransaction"], "jws");
                    match g.entitlement {
                        200 => (Code::OK, Json(json!({"tier":{"id":"personal","name":"Personal Cloud","wordsPerPeriod":100000},"expiresAt":"2026-11-01T00:00:00Z"}))),
                        c => (Code::from_u16(c).unwrap(), Json(json!({"error":"no"}))),
                    }
                }),
            )
            .route(
                "/v1/topups/apple",
                put(|AxState(s): AxState<Shared>, h: HeaderMap, Json(b): Json<Value>| async move {
                    note(&s, &h);
                    let g = s.lock().unwrap();
                    if !g.valid.contains(&bearer(&h)) {
                        return (Code::UNAUTHORIZED, Json(json!({"error":"Unauthorized"})));
                    }
                    assert_eq!(b["signedTransaction"], "jws");
                    match g.entitlement {
                        200 => (Code::OK, Json(json!({"hours":10,"credited":true,"topupWords":90000}))),
                        c => (Code::from_u16(c).unwrap(), Json(json!({"error":"no"}))),
                    }
                }),
            )
            .route(
                "/v1/devices/push",
                put(|AxState(s): AxState<Shared>, h: HeaderMap, Json(b): Json<Value>| async move {
                    note(&s, &h);
                    s.lock().unwrap().push.push(b);
                    Code::NO_CONTENT
                }),
            )
            .with_state(svc.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), svc)
    }

    async fn pool_for(url: &str) -> SqlitePool {
        let pool = test_pool().await;
        set_setting(&pool, URL_KEY, url).await.unwrap();
        pool
    }

    async fn signed_in_pool() -> (SqlitePool, String, Shared) {
        let (url, svc) = serve().await;
        let pool = pool_for(&url).await;
        email_verify(&pool, "ann@example.com", "123456").await.unwrap();
        (pool, url, svc)
    }

    #[tokio::test]
    async fn cloud_no_token_is_signed_out_and_status_never_asks_the_service() {
        let (url, svc) = serve().await;
        let pool = pool_for(&url).await;
        let s = status(&pool).await;
        assert!(!s.signed_in && !s.stale && s.error.is_none() && s.account.is_none());
        assert_eq!(s.service_url.as_deref(), Some(url.as_str()));
        assert!(svc.lock().unwrap().clients.is_empty());
    }

    #[tokio::test]
    async fn cloud_email_sign_in_stores_a_session_and_status_speaks_in_words() {
        let (url, svc) = serve().await;
        let pool = pool_for(&url).await;
        email_start(&pool, "ann@example.com").await.unwrap();
        let s = email_verify(&pool, "ann@example.com", "123456").await.unwrap();
        assert!(s.signed_in && !s.stale, "{s:?}");
        assert_eq!(s.account.as_ref().unwrap().email.as_deref(), Some("ann@example.com"));
        assert_eq!(s.tier.as_ref().unwrap().words_per_period, 100000.0);
        assert_eq!(s.subscription.as_ref().unwrap().status, "active");
        assert!(s.subscription.as_ref().unwrap().will_renew);
        let u = s.usage.clone().unwrap();
        assert_eq!((u.words, u.limit_words), (1200.0, 100000.0));
        assert_eq!(s.app_account_token.as_deref(), Some("11111111-1111-4111-8111-111111111111"));
        assert_eq!(s.token_kind.as_deref(), Some("session"));
        assert_eq!(stored_token(&pool).await.as_deref(), Some("sess-1"));
        assert_eq!(svc.lock().unwrap().sessions, 1);
        let v = serde_json::to_value(&s).unwrap();
        for k in ["signedIn", "account", "tier", "subscription", "usage", "trialWordsLeft", "organization", "appAccountToken", "stale", "error", "serviceUrl", "tokenKind"] {
            assert!(v.get(k).is_some(), "status has {k}");
        }
        assert_eq!(v["usage"]["limitWords"], 100000.0);
        assert_eq!(v["tier"]["wordsPerPeriod"], 100000.0);
        // A wrong code is a refusal in words, and stores nothing.
        let pool2 = pool_for(&url).await;
        assert!(matches!(email_verify(&pool2, "ann@example.com", "000000").await, Err(CloudError::Service(m)) if m.contains("not right")));
        assert!(stored_token(&pool2).await.is_none());
        assert!(email_start(&pool2, "nonsense").await.is_err());
    }

    #[tokio::test]
    async fn cloud_a_trial_without_a_tier_reports_its_words_left() {
        let (pool, _url, svc) = signed_in_pool().await;
        svc.lock().unwrap().me_tier = false;
        let s = status(&pool).await;
        assert!(s.tier.is_none() && s.subscription.is_none());
        assert_eq!(s.trial_words_left, Some(8800.0));
    }

    #[tokio::test]
    async fn cloud_apple_sign_in_posts_the_credential() {
        let (url, svc) = serve().await;
        let pool = pool_for(&url).await;
        let s = sign_in_apple(&pool, "apple-jwt", "nonce", Some("auth-code")).await.unwrap();
        assert!(s.signed_in);
        assert_eq!(svc.lock().unwrap().sessions, 1);
        let pool2 = pool_for(&url).await;
        assert!(matches!(sign_in_apple(&pool2, "forged", "nonce", None).await, Err(CloudError::Service(m)) if m.contains("Apple")));
        assert!(stored_token(&pool2).await.is_none());
    }

    #[tokio::test]
    async fn cloud_google_sign_in_posts_the_id_token() {
        let (url, svc) = serve().await;
        let pool = pool_for(&url).await;
        let s = sign_in_google(&pool, "google-jwt", "nonce").await.unwrap();
        assert!(s.signed_in);
        assert_eq!(svc.lock().unwrap().sessions, 1);
        let pool2 = pool_for(&url).await;
        assert!(matches!(sign_in_google(&pool2, "forged", "nonce").await, Err(CloudError::Service(m)) if m.contains("Google")));
        assert!(stored_token(&pool2).await.is_none());
    }

    #[test]
    fn apple_body_carries_the_code_only_when_there_is_one() {
        let with = apple_sign_in_body("jwt", "nonce", Some(" abc "), "ios");
        assert_eq!(with["authorizationCode"], "abc");
        let without = apple_sign_in_body("jwt", "nonce", None, "ios");
        assert!(without.get("authorizationCode").is_none());
        assert!(apple_sign_in_body("jwt", "nonce", Some("  "), "ios").get("authorizationCode").is_none());
    }

    #[cfg(not(target_os = "ios"))]
    #[test]
    fn apple_sign_in_is_for_iphone_and_ipad() {
        assert_eq!(APPLE_SIGN_IN_UNAVAILABLE, "Sign in with Apple is available on iPhone and iPad.");
    }

    #[tokio::test]
    async fn cloud_an_expired_session_signs_out_and_says_sign_in() {
        let (pool, _url, svc) = signed_in_pool().await;
        status(&pool).await;
        svc.lock().unwrap().valid.clear(); // the service forgot the session
        let s = status(&pool).await;
        assert!(!s.signed_in && !s.stale, "{s:?}");
        assert_eq!(s.error.as_deref(), Some("Sign in to use Skjald Cloud"));
        assert!(stored_token(&pool).await.is_none(), "the dead session is forgotten");
        assert!(matches!(register_entitlement(&pool, "jws").await, Err(CloudError::SignInRequired)));
        // A 401 on another call clears it too and returns SignInRequired.
        let (pool, _url, svc) = signed_in_pool().await;
        svc.lock().unwrap().valid.clear();
        assert_eq!(register_entitlement(&pool, "jws").await, Err(CloudError::SignInRequired));
        assert!(stored_token(&pool).await.is_none());
    }

    #[tokio::test]
    async fn cloud_a_static_key_is_never_cleared() {
        let (url, svc) = serve().await;
        let pool = test_pool().await;
        store_static_key(&pool, &url, "beta-key").await.unwrap();
        let s = status(&pool).await;
        assert!(s.signed_in && !s.stale && s.error.is_none());
        assert_eq!(s.tier.as_ref().unwrap().id, "beta", "no quota applies to a beta key, so the UI must not ask for a plan");
        assert!(s.usage.is_none() && s.trial_words_left.is_none() && s.account.is_none());
        assert_eq!((s.token_kind.as_deref(), s.service_url.as_deref()), (Some("static"), Some(url.as_str())));
        svc.lock().unwrap().valid.clear();
        let s = status(&pool).await;
        assert!(!s.signed_in && s.error.is_some());
        assert_eq!(stored_token(&pool).await.as_deref(), Some("beta-key"), "a revoked key stays for the developer panel to replace");
        assert_eq!(svc.lock().unwrap().sessions, 0);
    }

    #[tokio::test]
    async fn cloud_status_offline_is_signed_in_and_stale_never_an_error() {
        let (pool, _url, _svc) = signed_in_pool().await;
        status(&pool).await;
        set_setting(&pool, URL_KEY, "http://127.0.0.1:1").await.unwrap();
        let s = status(&pool).await;
        assert!(s.signed_in && s.stale);
        assert_eq!(s.tier.as_ref().unwrap().id, "personal", "shows what it last knew");
        assert_eq!(s.usage.unwrap().words, 1200.0);
        assert_eq!(s.account.unwrap().email.as_deref(), Some("ann@example.com"));
        assert!(s.error.is_some());
        // Never reached at all: still signed in, with nothing to show.
        let fresh = test_pool().await;
        set_setting(&fresh, URL_KEY, "http://127.0.0.1:1").await.unwrap();
        set_setting(&fresh, TOKEN_KEY, "t").await.unwrap();
        set_setting(&fresh, KIND_KEY, KIND_SESSION).await.unwrap();
        let s = status(&fresh).await;
        assert!(s.signed_in && s.stale && s.tier.is_none());
    }

    #[tokio::test]
    async fn cloud_entitlement_registers_and_maps_refusals() {
        let (pool, _url, svc) = signed_in_pool().await;
        let r = register_entitlement(&pool, "jws").await.unwrap();
        assert_eq!((r.tier.as_deref(), r.expires_at.as_deref()), (Some("personal"), Some("2026-11-01T00:00:00Z")));
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!((v["tier"].as_str(), v["expiresAt"].as_str()), (Some("personal"), Some("2026-11-01T00:00:00Z")));
        svc.lock().unwrap().entitlement = 422;
        assert!(matches!(register_entitlement(&pool, "jws").await, Err(CloudError::Service(m)) if m.contains("could not be verified")));
        svc.lock().unwrap().entitlement = 409;
        assert!(matches!(register_entitlement(&pool, "jws").await, Err(CloudError::Service(m)) if m.contains("another account")));
        // Not signed in: nothing is sent.
        let none = pool_for("http://127.0.0.1:1").await;
        assert_eq!(register_entitlement(&none, "jws").await, Err(CloudError::SignInRequired));
    }

    #[tokio::test]
    async fn cloud_topup_registers_and_maps_refusals() {
        let (pool, _url, svc) = signed_in_pool().await;
        assert_eq!(register_topup(&pool, "jws").await.unwrap(), TopupResult { hours: 10, credited: true });
        svc.lock().unwrap().entitlement = 422;
        assert!(matches!(register_topup(&pool, "jws").await, Err(CloudError::Service(m)) if m.contains("could not be verified")));
        svc.lock().unwrap().entitlement = 409;
        assert!(matches!(register_topup(&pool, "jws").await, Err(CloudError::Service(m)) if m.contains("another account")));
        // Not signed in: nothing is sent.
        let none = pool_for("http://127.0.0.1:1").await;
        assert_eq!(register_topup(&none, "jws").await, Err(CloudError::SignInRequired));
    }

    #[tokio::test]
    async fn cloud_sign_out_tells_the_service_and_clears_the_device() {
        let (pool, url, svc) = signed_in_pool().await;
        sign_out(&pool).await;
        assert_eq!(svc.lock().unwrap().logouts, 1);
        assert!(stored_token(&pool).await.is_none());
        assert_eq!(service_url(&pool).await.as_deref(), Some(url.as_str()), "the address stays");
        assert!(!status(&pool).await.signed_in);
    }

    #[tokio::test]
    async fn cloud_sign_out_offline_still_clears_locally() {
        let pool = test_pool().await;
        set_setting(&pool, URL_KEY, "http://127.0.0.1:1").await.unwrap();
        set_setting(&pool, TOKEN_KEY, "t").await.unwrap();
        set_setting(&pool, KIND_KEY, KIND_SESSION).await.unwrap();
        sign_out(&pool).await;
        assert!(stored_token(&pool).await.is_none());
    }

    #[tokio::test]
    async fn cloud_delete_account_erases_on_the_service_and_clears_the_device() {
        let (pool, _url, svc) = signed_in_pool().await;
        let r = delete_account(&pool).await;
        assert!(r.service_deleted && r.message.is_none());
        assert!(svc.lock().unwrap().deleted);
        assert!(stored_token(&pool).await.is_none());
    }

    #[tokio::test]
    async fn cloud_delete_account_revokes_the_google_key_the_device_kept() {
        let (pool, _url, svc) = signed_in_pool().await;
        // A mock Google that records the form body of each revoke call.
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let app = Router::new()
            .route(
                "/google/revoke",
                post(|AxState(s): AxState<Arc<Mutex<Vec<String>>>>, body: String| async move {
                    s.lock().unwrap().push(body);
                    Code::OK
                }),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let google = Endpoints::mock(&format!("http://{}", listener.local_addr().unwrap()));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        remember_google_refresh_token(&pool, Some("g-refresh")).await;
        let r = delete_account_with(&pool, &google).await;
        assert!(r.service_deleted && svc.lock().unwrap().deleted);
        assert_eq!(*seen.lock().unwrap(), vec!["token=g-refresh".to_string()], "the refresh token alone, no client id or secret");
        assert_eq!(get_setting(&pool, GOOGLE_REFRESH_KEY).await.unwrap_or_default(), "", "the key is gone from the device");

        // No key kept (an email or Apple sign-in, or one from before this): nothing is sent to Google.
        let (pool, _url, _svc) = signed_in_pool().await;
        let r = delete_account_with(&pool, &google).await;
        assert!(r.service_deleted);
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn cloud_google_refused_revoke_does_not_change_the_delete_result() {
        let (pool, _url, _svc) = signed_in_pool().await;
        remember_google_refresh_token(&pool, Some("g-refresh")).await;
        let r = delete_account_with(&pool, &Endpoints::mock("http://127.0.0.1:1")).await;
        assert!(r.service_deleted && r.message.is_none());
        assert_eq!(get_setting(&pool, GOOGLE_REFRESH_KEY).await.unwrap_or_default(), "");
    }

    #[tokio::test]
    async fn cloud_sign_out_forgets_the_google_key_and_a_new_sign_in_replaces_it() {
        let (pool, _url, _svc) = signed_in_pool().await;
        remember_google_refresh_token(&pool, Some(" g-old ")).await;
        assert_eq!(get_setting(&pool, GOOGLE_REFRESH_KEY).await.as_deref(), Some("g-old"));
        remember_google_refresh_token(&pool, None).await;
        assert_eq!(get_setting(&pool, GOOGLE_REFRESH_KEY).await.unwrap_or_default(), "", "a sign-in with no key forgets the old one");
        remember_google_refresh_token(&pool, Some("g-new")).await;
        sign_out(&pool).await;
        assert_eq!(get_setting(&pool, GOOGLE_REFRESH_KEY).await.unwrap_or_default(), "");
    }

    #[tokio::test]
    async fn cloud_delete_account_offline_clears_locally_and_says_the_service_copy_remains() {
        let pool = test_pool().await;
        set_setting(&pool, URL_KEY, "http://127.0.0.1:1").await.unwrap();
        set_setting(&pool, TOKEN_KEY, "t").await.unwrap();
        set_setting(&pool, KIND_KEY, KIND_SESSION).await.unwrap();
        let r = delete_account(&pool).await;
        assert!(!r.service_deleted);
        assert!(r.message.unwrap().contains("not deleted"));
        assert!(stored_token(&pool).await.is_none());
        // A static key has no account to delete.
        let (url, _svc) = serve().await;
        let pool = test_pool().await;
        store_static_key(&pool, &url, "beta-key").await.unwrap();
        let r = delete_account(&pool).await;
        assert!(!r.service_deleted && r.message.is_some());
    }

    #[tokio::test]
    async fn cloud_dev_sign_in_works_when_the_service_allows_it_and_says_so_when_not() {
        let (url, _svc) = serve().await;
        let pool = pool_for(&url).await;
        let s = dev_sign_in(&pool, "dev@example.com").await.unwrap();
        assert!(s.signed_in && s.token_kind.as_deref() == Some("session"));
        // A service without DEV_LOGIN answers 404.
        let app = Router::new().route("/v1/auth/dev", post(|| async { (Code::NOT_FOUND, Json(json!({"error":"Not found"}))) }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let pool2 = pool_for(&format!("http://{addr}")).await;
        assert!(matches!(dev_sign_in(&pool2, "dev@example.com").await, Err(CloudError::Service(m)) if m.contains("does not allow")));
        assert!(stored_token(&pool2).await.is_none());
    }

    #[tokio::test]
    async fn cloud_every_request_carries_the_client_header() {
        let (pool, _url, svc) = signed_in_pool().await;
        status(&pool).await;
        register_entitlement(&pool, "jws").await.unwrap();
        email_start(&pool, "ann@example.com").await.unwrap();
        sign_out(&pool).await;
        let expected = crate::cloud::client::client_header();
        assert!(expected.ends_with(&format!("/{}", env!("CARGO_PKG_VERSION"))), "{expected}");
        assert!(expected.starts_with("macos/") || expected.starts_with("ios/") || expected.starts_with("desktop/"));
        let g = svc.lock().unwrap();
        assert!(g.clients.len() >= 5);
        assert!(g.clients.iter().all(|c| c.as_deref() == Some(expected.as_str())), "{:?}", g.clients);
    }

    #[test]
    fn only_https_or_this_machine_is_a_service_address() {
        assert_eq!(validate_service_url(" https://cloud.example.com/ ").unwrap(), "https://cloud.example.com");
        assert_eq!(validate_service_url("http://localhost:8787").unwrap(), "http://localhost:8787");
        assert_eq!(validate_service_url("http://127.0.0.1:8787/").unwrap(), "http://127.0.0.1:8787");
        for bad in ["http://cloud.example.com", "http://localhost.example.com", "http://127.0.0.1.evil.io", "ftp://x", "cloud.example.com", "", "https://"] {
            assert!(validate_service_url(bad).is_err(), "{bad} must be refused");
        }
    }

    #[tokio::test]
    async fn changing_the_service_forgets_the_token_but_the_same_service_keeps_it() {
        let (pool, url, _svc) = signed_in_pool().await;
        set_service_url(&pool, &url).await.unwrap();
        assert!(stored_token(&pool).await.is_some(), "same address: nothing to forget");
        set_service_url(&pool, "https://other.example.com").await.unwrap();
        assert!(stored_token(&pool).await.is_none(), "a token must never be sent to a different service");
        assert_eq!(token_kind(&pool).await, None);
        assert_eq!(service_url(&pool).await.as_deref(), Some("https://other.example.com"));
        assert!(set_service_url(&pool, "http://evil.example.com").await.is_err());
        assert_eq!(service_url(&pool).await.as_deref(), Some("https://other.example.com"), "a refused address changes nothing");
    }

    #[tokio::test]
    async fn the_developer_commands_keep_working() {
        let (url, _svc) = serve().await;
        let pool = test_pool().await;
        store_static_key(&pool, &url, "beta-key").await.unwrap();
        assert_eq!(token_kind(&pool).await.as_deref(), Some("static"));
        clear_local(&pool).await.unwrap();
        assert!(stored_token(&pool).await.is_none());
        assert_eq!(get_setting(&pool, URL_KEY).await.unwrap_or_default(), "");
    }

    /// Against a running `cloud/` service started with `DEV_LOGIN=1` (v3 routes):
    /// `CLOUD_TEST_URL=http://localhost:8791 cargo test -p skjald --lib live_account -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_account_round_trip() {
        let url = std::env::var("CLOUD_TEST_URL").expect("CLOUD_TEST_URL");
        let pool = pool_for(&url).await;
        let email = format!("live-{}@example.com", std::process::id());
        let s = dev_sign_in(&pool, &email).await.unwrap();
        println!("status after dev sign-in: {s:?}");
        assert!(s.signed_in && !s.stale && s.account.is_some() && s.app_account_token.is_some());
        assert!(s.tier.is_none() && s.trial_words_left.is_some(), "a new account is on its trial");
        let refused = register_entitlement(&pool, "aaa.bbb.ccc").await;
        println!("entitlement with a bogus JWS: {refused:?}");
        assert!(matches!(refused, Err(CloudError::Service(_))));
        sign_out(&pool).await;
        assert!(!status(&pool).await.signed_in);
        // A signed-out token is refused: sign in again, then delete the account.
        dev_sign_in(&pool, &email).await.unwrap();
        let r = delete_account(&pool).await;
        println!("delete: {r:?}");
        assert!(r.service_deleted);
        assert!(!status(&pool).await.signed_in);
    }

    /// A beta key is one of the service's `API_KEYS`; it answers 403 on `/v1/me`, which the app reads as
    /// "signed in, on the cloud plan"; a wrong key is signed out.
    /// `CLOUD_TEST_URL=http://localhost:8787 CLOUD_TEST_TOKEN=<beta key> cargo test -p skjald --lib live_beta -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_beta_key_status() {
        let (url, token) = (std::env::var("CLOUD_TEST_URL").expect("CLOUD_TEST_URL"), std::env::var("CLOUD_TEST_TOKEN").expect("CLOUD_TEST_TOKEN"));
        let pool = test_pool().await;
        store_static_key(&pool, &url, &token).await.unwrap();
        let s = status(&pool).await;
        assert!(s.signed_in && !s.stale, "{s:?}");
        assert_eq!(s.tier.as_ref().map(|t| t.id.as_str()), Some("beta"));
        store_static_key(&pool, &url, "not-a-key").await.unwrap();
        let s = status(&pool).await;
        assert!(!s.signed_in && s.error.is_some(), "{s:?}");
    }
}
