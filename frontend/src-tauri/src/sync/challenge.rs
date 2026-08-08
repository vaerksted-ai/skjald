//! Challenge-response signing for vaerksted-sync's device-cert auth (design
//! doc §6 step 4, and `maskin/packages/vaerksted-crypto/src/index.ts`'s
//! `canonicalChallengePayload`/`signChallenge`, which this must byte-for-byte
//! match).
//!
//! **Why this is hand-built instead of `serde_json::to_string`:** a Rust
//! struct serialized via serde could reorder fields (it won't here, since
//! serde preserves declaration order by default, but that's an implicit
//! guarantee callers shouldn't have to reason about) or format the
//! `timestamp` integer differently (e.g. as a float if the field were ever
//! `f64` instead of `i64`). The TypeScript side does
//! `JSON.stringify({ nonce, timestamp })`, which for a `string` + `number`
//! input produces exactly `{"nonce":"<nonce>","timestamp":<timestamp>}` with
//! no whitespace and `timestamp` as a bare integer (`JSON.stringify` never
//! prints a trailing `.0` for a whole-number JS `number`). Building the same
//! literal byte string by hand in Rust removes any dependency on serde's
//! (currently-matching, but not contractually guaranteed) behavior.
//!
//! **Known limitation:** this assumes `nonce` never contains a `"` or `\`
//! character that would need JSON escaping -- true for any reasonable
//! server-issued nonce (random hex/base64url token), and the TypeScript
//! side's `JSON.stringify` would escape such characters where this hand-built
//! version would not, so a nonce containing them would break the match this
//! module exists to guarantee. Not expected in practice; flagged here rather
//! than silently assumed.

use ed25519_dalek::{Signer, SigningKey, VerifyingKey};

/// Canonical (fixed-key-order, no-whitespace) JSON serialization of a
/// challenge payload -- must match
/// `canonicalChallengePayload(nonce, timestamp)` in
/// `packages/vaerksted-crypto/src/index.ts` exactly.
pub fn canonical_challenge_payload(nonce: &str, timestamp: i64) -> String {
    format!(r#"{{"nonce":"{}","timestamp":{}}}"#, nonce, timestamp)
}

/// Signs `{nonce, timestamp}` with this device's Ed25519 private key and
/// returns the lowercase-hex-encoded signature -- the `X-Signature` header
/// value for every authenticated vaerksted-sync request (design doc §6 step
/// 4). Mirrors `signChallenge` in `vaerksted-crypto`.
pub fn sign_challenge(signing_key: &SigningKey, nonce: &str, timestamp: i64) -> String {
    let message = canonical_challenge_payload(nonce, timestamp);
    let signature = signing_key.sign(message.as_bytes());
    hex::encode(signature.to_bytes())
}

/// Verifies a challenge signature against a device's public key. Not used by
/// this client today (vaerksted-sync does the verifying), but kept alongside
/// `sign_challenge` for symmetry and so a future local test double doesn't
/// need to reimplement it. Returns `false` (never panics/errors) for a
/// malformed hex key/signature, mirroring `verifyChallenge`'s behavior on the
/// TypeScript side.
pub fn verify_challenge(public_key_hex: &str, signature_hex: &str, nonce: &str, timestamp: i64) -> bool {
    let Ok(key_bytes) = hex::decode(public_key_hex) else {
        return false;
    };
    let Ok(key_bytes): Result<[u8; 32], _> = key_bytes.try_into() else {
        return false;
    };
    let Ok(verifying_key) = VerifyingKey::from_bytes(&key_bytes) else {
        return false;
    };
    let Ok(sig_bytes) = hex::decode(signature_hex) else {
        return false;
    };
    let Ok(sig_bytes): Result<[u8; 64], _> = sig_bytes.try_into() else {
        return false;
    };
    let signature = ed25519_dalek::Signature::from_bytes(&sig_bytes);
    let message = canonical_challenge_payload(nonce, timestamp);
    verifying_key.verify_strict(message.as_bytes(), &signature).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::OsRng;

    #[test]
    fn canonical_payload_matches_the_typescript_side_byte_for_byte() {
        // Must equal `JSON.stringify({ nonce: "abc123", timestamp: 1700000000000 })`
        // from packages/vaerksted-crypto/src/index.ts's canonicalChallengePayload.
        let payload = canonical_challenge_payload("abc123", 1700000000000);
        assert_eq!(payload, r#"{"nonce":"abc123","timestamp":1700000000000}"#);
    }

    #[test]
    fn canonical_payload_has_no_whitespace_and_integer_timestamp() {
        let payload = canonical_challenge_payload("n", 42);
        assert_eq!(payload, r#"{"nonce":"n","timestamp":42}"#);
        assert!(!payload.contains(' '));
        assert!(!payload.contains(".0"));
    }

    #[test]
    fn sign_then_verify_round_trips() {
        let signing_key = SigningKey::generate(&mut OsRng);
        let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
        let signature = sign_challenge(&signing_key, "nonce-1", 1234567890);

        assert!(verify_challenge(&public_key_hex, &signature, "nonce-1", 1234567890));
    }

    #[test]
    fn verify_rejects_a_mismatched_payload() {
        let signing_key = SigningKey::generate(&mut OsRng);
        let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
        let signature = sign_challenge(&signing_key, "nonce-1", 1234567890);

        // Different timestamp -> different canonical payload -> signature no
        // longer verifies. Must return false, never panic.
        assert!(!verify_challenge(&public_key_hex, &signature, "nonce-1", 1234567891));
    }

    #[test]
    fn verify_returns_false_for_garbage_input_instead_of_panicking() {
        assert!(!verify_challenge("not-hex", "also-not-hex", "n", 1));
        assert!(!verify_challenge("", "", "n", 1));
    }
}
