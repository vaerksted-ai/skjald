//! Background cert-renewal worker (vaerksted-auth-and-sync M3). Follows the
//! same lifecycle shape as `webhooks::delivery_worker`'s crash-safe resume:
//! spawned once from `lib.rs`'s setup hook via `spawn` below (see
//! `webhooks::commands::spawn_startup_resume` for the pattern this mirrors),
//! then runs for the lifetime of the app on a periodic timer rather than a
//! one-shot resume.
//!
//! **Hard invariant (design doc §6): this worker only ever gates *sync*, never
//! local functionality.** Every failure path here logs and leaves the
//! existing (possibly stale/expired) `device_cert` row untouched -- it never
//! deletes it, never panics, and nothing else in the app reads this worker's
//! success/failure to decide whether to allow recording, transcription, or
//! local storage.

use crate::database::repositories::device_cert::DeviceCertRepository;
use crate::identity::{self, keypair};
use crate::sync::client::{refresh_supabase_session, SyncClient};
use crate::sync::{device_display_name, refresh_token};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use sqlx::SqlitePool;
use std::time::Duration;

/// How often the worker wakes up to check `device_cert.expires_at`. Cheap to
/// check (one SQLite read + one keychain read on the happy "not due yet"
/// path), so an hourly cadence comfortably covers renewal windows measured
/// in hours without meaningfully increasing battery/wake load.
const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Renew when the cached cert is within this long of expiring. vaerksted-auth
/// currently issues 24h certs (`devices.ts`'s `DEVICE_CERT_TTL_MS`) -- 6h
/// leaves multiple retry opportunities (this worker's own hourly checks,
/// plus whatever happens on next app launch) before the cert actually lapses,
/// without renewing so early that it burns through Supabase refresh-token
/// rotations for no reason.
const RENEWAL_WINDOW: ChronoDuration = ChronoDuration::hours(6);

/// vaerksted-auth's dedicated Supabase project URL/anon key (design doc §6a).
/// Same "hardcoded placeholder, needs real config before shipping" caveat as
/// `client::DEFAULT_VAERKSTED_AUTH_BASE_URL` -- and deliberately **not** the
/// same env vars as the frontend's `NEXT_PUBLIC_VAERKSTED_SUPABASE_URL` /
/// `NEXT_PUBLIC_VAERKSTED_SUPABASE_ANON_KEY`: those get inlined into the
/// static-exported JS bundle at Next.js build time and are not readable as
/// OS process environment variables at Tauri runtime, so the Rust side needs
/// its own (same underlying values, different plumbing).
const DEFAULT_SUPABASE_URL: &str = "https://project.supabase.co";
const DEFAULT_SUPABASE_ANON_KEY: &str = "";

fn supabase_url() -> String {
    std::env::var("VAERKSTED_SUPABASE_URL").unwrap_or_else(|_| DEFAULT_SUPABASE_URL.to_string())
}

fn supabase_anon_key() -> String {
    std::env::var("VAERKSTED_SUPABASE_ANON_KEY").unwrap_or_else(|_| DEFAULT_SUPABASE_ANON_KEY.to_string())
}

/// Spawns the renewal loop. Fire-and-forget, like `webhooks::commands::spawn_startup_resume`
/// -- callers don't await this, and it runs for the lifetime of the app.
pub fn spawn(pool: SqlitePool) {
    tauri::async_runtime::spawn(async move {
        loop {
            check_and_renew(&pool).await;
            tokio::time::sleep(CHECK_INTERVAL).await;
        }
    });
}

async fn check_and_renew(pool: &SqlitePool) {
    let cert = match DeviceCertRepository::get(pool).await {
        Ok(Some(cert)) => cert,
        // Sync was never enabled -- nothing to renew. Not an error.
        Ok(None) => return,
        Err(e) => {
            log::warn!("Cert renewal: failed to load local device cert: {}", e);
            return;
        }
    };

    let expires_at = match DateTime::parse_from_rfc3339(&cert.expires_at) {
        Ok(dt) => dt.with_timezone(&Utc),
        Err(e) => {
            log::warn!(
                "Cert renewal: stored device_cert.expires_at '{}' is not valid RFC3339 ({}); leaving cert as-is",
                cert.expires_at,
                e
            );
            return;
        }
    };

    if expires_at - Utc::now() > RENEWAL_WINDOW {
        // Not due yet.
        return;
    }

    let Ok(Some(stored_refresh_token)) = refresh_token::load_refresh_token() else {
        log::info!(
            "Cert renewal: device cert for {} is nearing/past expiry but no Supabase refresh \
             token is stored -- sync will be unavailable until the user re-runs enable_sync",
            cert.device_id
        );
        return;
    };

    let supabase_url = supabase_url();
    let supabase_anon_key = supabase_anon_key();

    let session = match refresh_supabase_session(&supabase_url, &supabase_anon_key, &stored_refresh_token).await {
        Ok(session) => session,
        Err(e) => {
            // Covers both a genuinely expired refresh token and this
            // environment's unverified assumption about Supabase's REST
            // refresh contract (see `client::refresh_supabase_session`'s doc
            // comment) -- either way, the correct behavior is the same:
            // log and leave the stale cert in place.
            log::warn!(
                "Cert renewal: Supabase refresh-token exchange failed, leaving existing cert in place: {}",
                e
            );
            return;
        }
    };

    // Refresh tokens commonly rotate on use -- persist whatever Supabase
    // returned so the next renewal attempt uses the current one, regardless
    // of whether it's the same value we sent.
    if let Err(e) = refresh_token::store_refresh_token(&session.refresh_token) {
        log::warn!(
            "Cert renewal: failed to persist rotated Supabase refresh token: {}",
            e
        );
        // Non-fatal: continue with the freshly obtained access token below,
        // even though the *next* renewal attempt may now fail if the old
        // refresh token was single-use and got invalidated by this exchange.
    }

    let signing_key = match keypair::load_or_generate_signing_key() {
        Ok(key) => key,
        Err(e) => {
            log::warn!("Cert renewal: failed to load device identity key: {}", e);
            return;
        }
    };
    let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let platform = identity::current_platform();
    let display_name = device_display_name();

    let client = SyncClient::new();

    let identity_response = match client.create_or_login_identity(&session.access_token).await {
        Ok(resp) => resp,
        Err(e) => {
            log::warn!(
                "Cert renewal: POST /identities failed, leaving existing cert in place: {}",
                e
            );
            return;
        }
    };

    // NOTE: vaerksted-auth's `POST /devices` (M2, `routes/devices.ts`)
    // currently rejects a second registration of the same public key with a
    // 409 conflict (unique constraint on `device.public_key`) -- it has no
    // "reissue a cert for my existing device row" endpoint. That means this
    // renewal call is expected to hit that 409 on every run against the real
    // service as implemented today, not just on genuine failures. This is
    // handled the same way as any other renewal failure (log + keep the
    // stale cert) rather than treated as special, since M2 is a fixed,
    // already-implemented contract this milestone builds against rather
    // than modifies -- but it means silent renewal will not actually
    // succeed until vaerksted-auth grows a reissue path. Flagged here for
    // whoever picks that up.
    let cert = match client
        .register_device(&identity_response.session_token, &public_key_hex, platform, Some(&display_name))
        .await
    {
        Ok(cert) => cert,
        Err(e) => {
            log::warn!(
                "Cert renewal: POST /devices failed, leaving existing cert in place: {}",
                e
            );
            return;
        }
    };
    // `identity_response.session_token` deliberately not persisted -- same
    // rule as `sync::commands::enable_sync`.

    if let Err(e) = DeviceCertRepository::upsert(
        pool,
        &cert.device_id,
        &cert.identity_id,
        &cert.public_key,
        &cert.expires_at,
        &cert.signature,
    )
    .await
    {
        log::warn!("Cert renewal: failed to store renewed device cert: {}", e);
        return;
    }

    log::info!(
        "Cert renewal: renewed device cert for {} (identity {})",
        cert.device_id,
        cert.identity_id
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn does_nothing_when_no_cert_exists() {
        let pool = test_pool().await;
        // Just proves this doesn't panic / doesn't error when sync was never enabled.
        check_and_renew(&pool).await;
        assert!(DeviceCertRepository::get(&pool).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn leaves_non_expiring_cert_untouched() {
        let pool = test_pool().await;
        let far_future = (Utc::now() + ChronoDuration::days(30)).to_rfc3339();
        DeviceCertRepository::upsert(&pool, "dev-1", "id-1", "pk", &far_future, "sig")
            .await
            .unwrap();

        check_and_renew(&pool).await;

        let cert = DeviceCertRepository::get(&pool).await.unwrap().unwrap();
        assert_eq!(cert.device_id, "dev-1");
        assert_eq!(cert.expires_at, far_future);
    }

    // An "expiring cert + no refresh token stored" case is deliberately not
    // covered by an automated test here: exercising it through the public
    // `check_and_renew` entry point would go through `refresh_token::load_refresh_token`,
    // which opens the *real* OS keychain (see that module's doc comment) --
    // unsafe to depend on in a parallel, possibly-sandboxed/headless test
    // run (may prompt for access, or behave differently across CI
    // environments). `refresh_token.rs`'s own tests already cover the
    // underlying keychain round-trip logic against an injected mock
    // credential, which is the piece worth unit-testing in isolation.
}
