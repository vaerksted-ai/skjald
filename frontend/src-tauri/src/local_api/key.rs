use rand::RngCore;
use sha2::{Digest, Sha256};

/// Generates a new local API key: `sk_local_` + 32 random bytes, hex-encoded.
/// Returned to the caller in plaintext exactly once by the Tauri command that
/// calls this — only its hash is ever persisted.
pub fn generate_api_key() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    format!("sk_local_{}", hex::encode(bytes))
}

/// SHA-256 is proportionate here (not argon2/bcrypt): this hashes a 256-bit
/// random token we generated ourselves, not a user-chosen password, so there
/// is no offline-guessing risk to defend against with a slow KDF.
pub fn hash_api_key(key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_key_has_expected_shape() {
        let key = generate_api_key();
        let hex_part = key.strip_prefix("sk_local_").expect("sk_local_ prefix");
        assert_eq!(hex_part.len(), 64); // 32 random bytes, hex-encoded
        assert!(hex_part.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn generated_keys_are_unique() {
        let a = generate_api_key();
        let b = generate_api_key();
        assert_ne!(a, b);
    }

    #[test]
    fn hash_matches_known_sha256_vector() {
        // SHA256("abc") is a standard, widely published test vector.
        assert_eq!(
            hash_api_key("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hash_is_deterministic() {
        assert_eq!(hash_api_key("sk_local_x"), hash_api_key("sk_local_x"));
    }

    #[test]
    fn hash_differs_for_different_keys() {
        assert_ne!(hash_api_key("sk_local_a"), hash_api_key("sk_local_b"));
    }
}
