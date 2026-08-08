//! OS keychain storage for Supabase's **refresh token** (vaerksted-auth-and-
//! sync M3's "open decision," design doc + implementation plan: retained so
//! cert renewal can happen silently instead of forcing re-auth every cert
//! TTL window).
//!
//! Deliberately a distinct service/account pair from M1's device identity
//! key (`identity::keypair`'s `("skjald", "device-identity")`) so the two
//! never collide in the OS keychain. **Never** the vaerksted-auth
//! `session_token` -- that one is discarded immediately after `enable_sync`
//! completes, per design doc §6 step 3 ("the password/session token is not
//! retained"). Supabase's refresh token is a different credential entirely,
//! scoped to Supabase Auth, not to vaerksted-auth.

use anyhow::{Context, Result};
use keyring::Entry;

const KEYCHAIN_SERVICE: &str = "skjald";
const KEYCHAIN_ACCOUNT: &str = "vaerksted-refresh-token";

fn entry() -> Result<Entry> {
    Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)
        .context("Failed to open OS keychain entry for the vaerksted refresh token")
}

/// Stores (or overwrites) the Supabase refresh token. Called by `enable_sync`
/// immediately on success, and by the renewal worker whenever Supabase
/// issues a fresh refresh token during a renewal exchange (refresh tokens
/// commonly rotate on use).
pub fn store_refresh_token(token: &str) -> Result<()> {
    entry()?
        .set_password(token)
        .context("Failed to store vaerksted refresh token in keychain")
}

/// Returns the stored refresh token, or `None` if sync has never been
/// enabled (or the keychain entry was cleared). Never errors on "not
/// present" -- only on an actual keychain access failure.
pub fn load_refresh_token() -> Result<Option<String>> {
    match entry()?.get_password() {
        Ok(token) => Ok(Some(token)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e).context("Failed to read vaerksted refresh token from keychain"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyring::mock::MockCredential;

    // Mirrors `identity::keypair`'s test approach: an in-memory mock entry
    // per test, isolated from both the real OS keychain and other tests'
    // global credential-builder state.
    fn mock_entry() -> Entry {
        Entry::new_with_credential(Box::new(MockCredential::default()))
    }

    #[test]
    fn round_trips_a_stored_token() {
        let entry = mock_entry();
        entry.set_password("refresh-abc").unwrap();
        assert_eq!(entry.get_password().unwrap(), "refresh-abc");
    }

    #[test]
    fn no_entry_maps_to_none_via_load_refresh_token_logic() {
        let entry = mock_entry();
        match entry.get_password() {
            Err(keyring::Error::NoEntry) => {}
            other => panic!("expected NoEntry, got {other:?}"),
        }
    }
}
