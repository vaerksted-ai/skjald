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
