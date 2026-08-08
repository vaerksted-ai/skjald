//! Local device Ed25519 identity keypair (vaerksted-auth-and-sync M1, design
//! doc §6 step 1: "Device keygen — local, offline, always").
//!
//! The private key is generated once per install and stored **only** in the
//! OS keychain via the `keyring` crate -- never in SQLite, never logged, and
//! never returned across the Tauri command boundary (only the derived public
//! key is -- see `identity::commands::get_device_identity`). Nothing in this
//! module makes a network call.

use anyhow::{Context, Result};
use ed25519_dalek::SigningKey;
use keyring::Entry;
use rand::rngs::OsRng;

/// Fixed keychain service/account identifying this device's identity key.
/// One keypair per install: every `Entry::new(SERVICE, ACCOUNT)` call
/// resolves to the same underlying OS credential.
const KEYCHAIN_SERVICE: &str = "skjald";
const KEYCHAIN_ACCOUNT: &str = "device-identity";

/// iOS keychain-support spike (design doc M1 task, cross-cutting decisions
/// table: "Needs a spike in M1 -- `keyring`'s iOS support must be verified
/// against Skjald's actual iOS build before relying on it").
///
/// Finding: **`keyring` 3.6.3 does claim iOS support.** Its own `Cargo.toml`
/// declares an optional `security-framework` dependency under *both*
/// `[target.'cfg(target_os = "macos")']` and `[target.'cfg(target_os =
/// "ios")']`, both gated by the single `apple-native` feature (enabled on
/// this project below in `Cargo.toml`), and the crate ships a dedicated
/// `src/ios.rs` keystore backend alongside `src/macos.rs` -- confirmed by
/// reading the crate's own source under `~/.cargo/registry` after `cargo
/// add`, not assumed from memory, since `keyring`'s API and target support
/// have changed across major versions (this project pins `keyring = "3.6.3"`
/// rather than the newest `4.x` because `4.x`'s MSRV of 1.88 is newer than
/// this crate's `rust-version = "1.77"` -- see the comment in `Cargo.toml`).
/// So no fallback to `security-framework` directly is needed: the same
/// `Entry`-based API in this file is expected to work unchanged on iOS.
///
/// **Not verified by an actual `aarch64-apple-ios` cross-compile in this
/// pass** -- that requires the iOS toolchain setup documented in
/// `skjald/CLAUDE.md`, out of scope for M1. This is a documentation-level
/// finding from the crate's manifest/source, not a confirmed link-time
/// result.
fn entry() -> Result<Entry> {
    Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT).context("Failed to open OS keychain entry")
}

/// Loads this device's Ed25519 identity key from the OS keychain, generating
/// and storing a new one if none exists yet. Idempotent -- safe to call on
/// every app start or every `get_device_identity` invocation.
pub fn load_or_generate_signing_key() -> Result<SigningKey> {
    let entry = entry()?;
    load_or_generate_signing_key_from_entry(&entry)
}

/// Same logic as `load_or_generate_signing_key`, but takes an already-open
/// `Entry` so it can be exercised in tests against `keyring`'s in-memory
/// mock credential store instead of a real OS keychain (see `tests` below).
fn load_or_generate_signing_key_from_entry(entry: &Entry) -> Result<SigningKey> {
    match entry.get_secret() {
        Ok(bytes) => {
            let key_bytes: [u8; 32] = bytes
                .as_slice()
                .try_into()
                .context("Stored device identity key has unexpected length")?;
            Ok(SigningKey::from_bytes(&key_bytes))
        }
        Err(keyring::Error::NoEntry) => {
            log::info!("No device identity key found in keychain; generating a new one");
            let signing_key = SigningKey::generate(&mut OsRng);
            entry
                .set_secret(&signing_key.to_bytes())
                .context("Failed to store new device identity key in keychain")?;
            Ok(signing_key)
        }
        Err(e) => Err(e).context("Failed to read device identity key from keychain"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyring::mock::MockCredential;

    /// A fresh in-memory mock keychain entry, isolated per test -- avoids
    /// touching the real OS keychain (which would prompt for access, or be
    /// unavailable entirely in a headless/CI/sandboxed build environment)
    /// and avoids the global `set_default_credential_builder` state that
    /// would otherwise leak between tests running in the same process.
    fn mock_entry() -> Entry {
        Entry::new_with_credential(Box::new(MockCredential::default()))
    }

    #[test]
    fn generates_a_key_when_none_exists() {
        let entry = mock_entry();
        let key = load_or_generate_signing_key_from_entry(&entry).expect("should generate");
        // A generated key's bytes are non-zero with overwhelming probability;
        // this mostly guards against an accidental all-zero placeholder.
        assert_ne!(key.to_bytes(), [0u8; 32]);
    }

    #[test]
    fn generate_then_load_returns_the_same_key() {
        let entry = mock_entry();
        let first = load_or_generate_signing_key_from_entry(&entry).expect("first call generates");
        let second = load_or_generate_signing_key_from_entry(&entry).expect("second call loads");
        assert_eq!(first.to_bytes(), second.to_bytes());
        assert_eq!(
            first.verifying_key().to_bytes(),
            second.verifying_key().to_bytes()
        );
    }

    #[test]
    fn two_independent_entries_generate_different_keys() {
        let a = load_or_generate_signing_key_from_entry(&mock_entry()).unwrap();
        let b = load_or_generate_signing_key_from_entry(&mock_entry()).unwrap();
        assert_ne!(a.to_bytes(), b.to_bytes());
    }

    #[test]
    fn generated_key_is_persisted_in_the_keychain_entry() {
        let entry = mock_entry();
        let key = load_or_generate_signing_key_from_entry(&entry).unwrap();
        let stored = entry.get_secret().expect("secret should now be set");
        assert_eq!(stored, key.to_bytes().to_vec());
    }
}
