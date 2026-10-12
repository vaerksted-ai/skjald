//! End-to-end encryption for synced objects (T-28): the account data key, the record envelope, the
//! recovery code that wraps the key, and key rotation.
//!
//! **Dormant.** Nothing in the app calls this yet; it is a library with tests. The exact byte formats,
//! parameters and threat model are in `docs/SYNC_CRYPTO.md`; this header repeats the parts another
//! implementation (Swift, TypeScript) must match.
//!
//! # Decisions taken for the open items in `docs/SYNC_DESIGN.md` section 8
//!
//! * **K1** (store a recovery-wrapped key on the server): recommended answer is NO in v1. This module only
//!   *produces and opens* a wrapped blob; where it is kept (a file the person saves, never the service) is
//!   the caller's decision.
//! * **K2**: XChaCha20-Poly1305 (RustCrypto `chacha20poly1305`), 24-byte random nonces. Note the contract
//!   draft says a 12-byte nonce; that predates choosing XChaCha and must be corrected to 24.
//! * **K3** (per-meeting subkeys): skipped. One account data key, no HKDF.
//! * **K4**: rotation only on demand; [`rotate`] is the pure per-object step.
//!
//! # Envelope (version 1)
//!
//! ```text
//! offset  size  field
//! 0       1     version = 0x01
//! 1       4     key id, u32 big endian
//! 5       24    nonce (random per encryption)
//! 29      n+16  XChaCha20-Poly1305 ciphertext (n = plaintext length, may be 0) followed by the 16-byte tag
//! ```
//!
//! Associated data (all integers big endian, `lp(x)` = u32 length then the UTF-8 bytes of `x`):
//!
//! ```text
//! "skjald/sync/record/v1\0" | version(1) | key_id(4) | lp(account_id) | lp(kind) | lp(object_id) | lp(hlc)
//! ```
//!
//! # Known-answer vectors (envelope)
//!
//! Key id `0x01020304`, key bytes `00 01 02 ... 1f`, nonce bytes `a0 a1 ... b7` (24 bytes), account id
//! `acct-1`, kind `outcome`, object id `meeting-123`, hlc `0001700000000-00001-abcd1234`, plaintext
//! `hello skjald` (UTF-8). The expected envelope in hex is the constant `KAT_ENVELOPE_HEX` in the test module
//! at the bottom of this file and in `docs/SYNC_CRYPTO.md`. The recovery-wrap vector is `KAT_WRAP_HEX` there.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

/// Envelope format version written and accepted.
pub const ENVELOPE_VERSION: u8 = 1;
/// Version byte of the recovery-wrapped key blob.
pub const WRAP_VERSION: u8 = 1;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
const HEADER_LEN: usize = 1 + 4 + NONCE_LEN; // 29
/// Shortest valid envelope: header plus the tag of an empty plaintext.
pub const MIN_ENVELOPE_LEN: usize = HEADER_LEN + TAG_LEN; // 45
/// Longest envelope accepted (plaintext about 16 MiB). A transcript hour is tens of KB; this is a sanity cap.
pub const MAX_ENVELOPE_LEN: usize = 16 * 1024 * 1024;
/// Longest account id, kind, object id or hlc accepted in the associated data.
pub const MAX_CONTEXT_FIELD_LEN: usize = 1024;

const RECORD_AD_DOMAIN: &[u8] = b"skjald/sync/record/v1\0";
const WRAP_AD_DOMAIN: &[u8] = b"skjald/recovery-wrap/v1\0";
const RECOVERY_CHECK_DOMAIN: &[u8] = b"skjald/recovery-check/v1\0";

/// Argon2id parameters written by [`wrap_data_key`]: 32 MiB, 3 passes, 1 lane. The code already carries
/// 128 bits, so the KDF is defence in depth; these stay well inside an iPhone app's (and an extension's)
/// memory budget and take a fraction of a second. They are stored in the blob, so they can be raised later.
pub const WRAP_M_COST_KIB: u32 = 32 * 1024;
pub const WRAP_T_COST: u32 = 3;
pub const WRAP_LANES: u8 = 1;
// Ceilings accepted when *reading* a blob (a blob is attacker-supplied: do not let it demand gigabytes).
const WRAP_MAX_M_COST_KIB: u32 = 256 * 1024;
const WRAP_MAX_T_COST: u32 = 10;
const WRAP_MAX_LANES: u8 = 4;
const WRAP_SALT_LEN: usize = 16;
// version | m | t | lanes | salt | key id
const WRAP_HEADER_LEN: usize = 1 + 4 + 4 + 1 + WRAP_SALT_LEN + 4; // 30
const WRAP_BLOB_LEN: usize = WRAP_HEADER_LEN + NONCE_LEN + KEY_LEN + TAG_LEN; // 102

/// Everything that can go wrong. No variant carries plaintext, key material or ciphertext bytes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CryptoError {
    /// The version byte is not one this build understands (the byte is not secret).
    #[error("unsupported format version {0}")]
    UnsupportedVersion(u8),
    /// Shorter than the fixed header plus tag.
    #[error("data is truncated")]
    Truncated,
    /// Longer than the accepted maximum, or a blob with the wrong fixed length.
    #[error("data has an invalid length")]
    BadLength,
    /// The envelope was made under a different key id than the key supplied: the caller should look up
    /// `expected` (see [`envelope_key_id`]) and, if it does not have it, show "needs the key".
    #[error("wrong key: envelope uses key id {expected}, key supplied has id {supplied}")]
    WrongKey { expected: u32, supplied: u32 },
    /// Authentication failed. A wrong key with the right id, the wrong object context (account, kind,
    /// object id, hlc) and any modified byte are deliberately indistinguishable.
    #[error("authentication failed: wrong key, wrong context, or the data was modified")]
    Authentication,
    /// An account id, kind, object id or hlc was empty or too long.
    #[error("invalid object context")]
    InvalidContext,
    /// Rotation was asked to move an object to the key id it already has.
    #[error("new key has the same id as the old key")]
    SameKeyId,
    /// The OS random number generator failed.
    #[error("the system random number generator failed")]
    Random,
    /// Argon2 refused the parameters or ran out of memory.
    #[error("key derivation failed")]
    Kdf,
    /// The recovery code is not well formed (see [`RecoveryCodeError`]).
    #[error(transparent)]
    RecoveryCode(#[from] RecoveryCodeError),
    /// The wrapped blob asks for more work than any version of this app writes.
    #[error("wrapped key parameters are out of range")]
    WrapParameters,
}

/// Why a typed recovery code was rejected, found *before* any key derivation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RecoveryCodeError {
    /// Not 32 characters once spaces and hyphens are removed.
    #[error("recovery code has the wrong length")]
    BadLength,
    /// A character that is not in the alphabet (position counts characters, from 1).
    #[error("recovery code has an invalid character at position {0}")]
    BadCharacter(usize),
    /// The checksum does not match: a mistyped or mis-copied code.
    #[error("recovery code does not check out; look for a typo")]
    Checksum,
}

// ------------------------------------------------------------------------------------------------
// The data key
// ------------------------------------------------------------------------------------------------

/// The account data key (32 bytes) and its id. Zeroized on drop; `Debug` never prints the bytes.
pub struct DataKey {
    id: u32,
    bytes: [u8; KEY_LEN],
}

impl DataKey {
    /// 32 fresh bytes from the OS CSPRNG under the given key id.
    pub fn generate(id: u32) -> Result<Self, CryptoError> {
        let mut bytes = [0u8; KEY_LEN];
        OsRng.try_fill_bytes(&mut bytes).map_err(|_| CryptoError::Random)?;
        Ok(Self { id, bytes })
    }

    /// Rebuilds a key read from a [`KeyStore`] or a test vector.
    pub fn from_bytes(id: u32, bytes: [u8; KEY_LEN]) -> Self {
        Self { id, bytes }
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    /// The raw key, for a [`KeyStore`] implementation to hand to the Keychain. The copy is zeroized on drop.
    pub fn to_bytes(&self) -> Zeroizing<[u8; KEY_LEN]> {
        Zeroizing::new(self.bytes)
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(Key::from_slice(&self.bytes))
    }
}

impl Clone for DataKey {
    fn clone(&self) -> Self {
        Self { id: self.id, bytes: self.bytes }
    }
}

impl Drop for DataKey {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

impl fmt::Debug for DataKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DataKey(id={}, <redacted>)", self.id)
    }
}

/// Constant-time equality of the key bytes and equal ids.
impl PartialEq for DataKey {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && bool::from(self.bytes.ct_eq(&other.bytes))
    }
}
impl Eq for DataKey {}

// ------------------------------------------------------------------------------------------------
// Records
// ------------------------------------------------------------------------------------------------

/// What an encrypted record is bound to. These four values form the associated data, so a record moved to
/// another object, kind, account or clock value fails to open.
#[derive(Debug, Clone, Copy)]
pub struct ObjectContext<'a> {
    pub account_id: &'a str,
    pub kind: &'a str,
    pub object_id: &'a str,
    pub hlc: &'a str,
}

fn push_lp(out: &mut Vec<u8>, s: &str) -> Result<(), CryptoError> {
    if s.is_empty() || s.len() > MAX_CONTEXT_FIELD_LEN {
        return Err(CryptoError::InvalidContext);
    }
    out.extend_from_slice(&(s.len() as u32).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

fn record_ad(key_id: u32, ctx: &ObjectContext<'_>) -> Result<Vec<u8>, CryptoError> {
    let mut ad = Vec::with_capacity(RECORD_AD_DOMAIN.len() + 5 + 16 + 4 * MAX_CONTEXT_FIELD_LEN.min(128));
    ad.extend_from_slice(RECORD_AD_DOMAIN);
    ad.push(ENVELOPE_VERSION);
    ad.extend_from_slice(&key_id.to_be_bytes());
    push_lp(&mut ad, ctx.account_id)?;
    push_lp(&mut ad, ctx.kind)?;
    push_lp(&mut ad, ctx.object_id)?;
    push_lp(&mut ad, ctx.hlc)?;
    Ok(ad)
}

/// Encrypts `plaintext` for the object described by `ctx` under `key`, with a fresh random nonce.
pub fn seal(key: &DataKey, ctx: &ObjectContext<'_>, plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let mut nonce = [0u8; NONCE_LEN];
    OsRng.try_fill_bytes(&mut nonce).map_err(|_| CryptoError::Random)?;
    seal_with_nonce(key, ctx, plaintext, &nonce)
}

/// [`seal`] with a caller-chosen nonce. **Only for known-answer tests**: reusing a nonce under one key breaks
/// the cipher's confidentiality and authenticity.
pub(crate) fn seal_with_nonce(
    key: &DataKey,
    ctx: &ObjectContext<'_>,
    plaintext: &[u8],
    nonce: &[u8; NONCE_LEN],
) -> Result<Vec<u8>, CryptoError> {
    if plaintext.len() + MIN_ENVELOPE_LEN > MAX_ENVELOPE_LEN {
        return Err(CryptoError::BadLength);
    }
    let ad = record_ad(key.id, ctx)?;
    let ct = key
        .cipher()
        .encrypt(XNonce::from_slice(nonce), Payload { msg: plaintext, aad: &ad })
        .map_err(|_| CryptoError::Authentication)?;
    let mut out = Vec::with_capacity(HEADER_LEN + ct.len());
    out.push(ENVELOPE_VERSION);
    out.extend_from_slice(&key.id.to_be_bytes());
    out.extend_from_slice(nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Reads the key id of an envelope without decrypting it, to look the key up. Checks version and length only.
pub fn envelope_key_id(envelope: &[u8]) -> Result<u32, CryptoError> {
    check_envelope_shape(envelope)?;
    Ok(u32::from_be_bytes([envelope[1], envelope[2], envelope[3], envelope[4]]))
}

fn check_envelope_shape(envelope: &[u8]) -> Result<(), CryptoError> {
    match envelope.first() {
        None => return Err(CryptoError::Truncated),
        Some(&v) if v != ENVELOPE_VERSION => return Err(CryptoError::UnsupportedVersion(v)),
        _ => {}
    }
    if envelope.len() < MIN_ENVELOPE_LEN {
        return Err(CryptoError::Truncated);
    }
    if envelope.len() > MAX_ENVELOPE_LEN {
        return Err(CryptoError::BadLength);
    }
    Ok(())
}

/// Decrypts an envelope. The returned plaintext is zeroized when dropped.
pub fn open(key: &DataKey, ctx: &ObjectContext<'_>, envelope: &[u8]) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let env_key_id = envelope_key_id(envelope)?;
    if env_key_id != key.id {
        return Err(CryptoError::WrongKey { expected: env_key_id, supplied: key.id });
    }
    let ad = record_ad(env_key_id, ctx)?;
    let nonce = &envelope[5..HEADER_LEN];
    let pt = key
        .cipher()
        .decrypt(XNonce::from_slice(nonce), Payload { msg: &envelope[HEADER_LEN..], aad: &ad })
        .map_err(|_| CryptoError::Authentication)?;
    Ok(Zeroizing::new(pt))
}

/// Re-encrypts one object under a new key (key rotation, design K4). Pure: no I/O, no state. The context
/// (including the hlc) is unchanged, so the server's ordering is not disturbed; the caller decides whether
/// to also advance the hlc when it pushes.
pub fn rotate(
    old_key: &DataKey,
    new_key: &DataKey,
    ctx: &ObjectContext<'_>,
    envelope: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if old_key.id == new_key.id {
        return Err(CryptoError::SameKeyId);
    }
    let pt = open(old_key, ctx, envelope)?;
    seal(new_key, ctx, &pt)
}

// ------------------------------------------------------------------------------------------------
// Recovery code
// ------------------------------------------------------------------------------------------------

// Crockford base32: no I, L, O, U. Typed O, I and L are read as 0, 1, 1.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_BYTES: usize = 16;
const CODE_DATA_CHARS: usize = 26; // 130 bits for 128; the last two bits are zero
const CODE_CHECK_CHARS: usize = 6; // 30 bits
const CODE_CHARS: usize = CODE_DATA_CHARS + CODE_CHECK_CHARS; // 32

/// A 128-bit recovery code. Shown once as 8 groups of 4 characters (`ABCD-...`), 26 characters of key plus 6
/// of checksum. Zeroized on drop.
pub struct RecoveryCode {
    bytes: [u8; CODE_BYTES],
}

impl RecoveryCode {
    pub fn generate() -> Result<Self, CryptoError> {
        let mut bytes = [0u8; CODE_BYTES];
        OsRng.try_fill_bytes(&mut bytes).map_err(|_| CryptoError::Random)?;
        Ok(Self { bytes })
    }

    pub fn from_bytes(bytes: [u8; CODE_BYTES]) -> Self {
        Self { bytes }
    }

    /// The text to show: 8 groups of 4 separated by hyphens.
    pub fn display(&self) -> Zeroizing<String> {
        let mut chars = Zeroizing::new(Vec::with_capacity(CODE_CHARS));
        encode_bits(&self.bytes, CODE_DATA_CHARS, &mut chars);
        let check = checksum_bits(&self.bytes);
        encode_bits(&check, CODE_CHECK_CHARS, &mut chars);
        let mut out = Zeroizing::new(String::with_capacity(CODE_CHARS + 7));
        for (i, c) in chars.iter().enumerate() {
            if i > 0 && i % 4 == 0 {
                out.push('-');
            }
            out.push(*c as char);
        }
        out
    }

    /// Reads a typed code: case-insensitive, spaces and hyphens ignored, `O`/`I`/`L` read as `0`/`1`/`1`.
    /// Length, alphabet and checksum are verified here, before any key derivation.
    pub fn parse(text: &str) -> Result<Self, RecoveryCodeError> {
        let mut vals = Zeroizing::new(Vec::<u8>::with_capacity(CODE_CHARS));
        let mut pos = 0usize;
        for ch in text.chars() {
            if ch == '-' || ch.is_whitespace() {
                continue;
            }
            pos += 1;
            let up = ch.to_ascii_uppercase();
            let up = match up {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            let v = if up.is_ascii() {
                ALPHABET.iter().position(|&a| a as char == up)
            } else {
                None
            };
            match v {
                Some(v) if vals.len() < CODE_CHARS => vals.push(v as u8),
                Some(_) => return Err(RecoveryCodeError::BadLength),
                None => return Err(RecoveryCodeError::BadCharacter(pos)),
            }
        }
        if vals.len() != CODE_CHARS {
            return Err(RecoveryCodeError::BadLength);
        }
        let mut bytes = [0u8; CODE_BYTES];
        let mut acc: u32 = 0;
        let mut nbits = 0u32;
        let mut idx = 0usize;
        for &v in &vals[..CODE_DATA_CHARS] {
            acc = (acc << 5) | v as u32;
            nbits += 5;
            while nbits >= 8 {
                nbits -= 8;
                if idx < CODE_BYTES {
                    bytes[idx] = (acc >> nbits) as u8;
                    idx += 1;
                }
                acc &= (1 << nbits) - 1;
            }
        }
        // 130 bits were read: 128 into bytes, and `nbits` (2) padding bits remain in `acc`; they must be 0.
        let padding_ok = acc == 0;
        let want = checksum_bits(&bytes);
        let mut want_chars = Zeroizing::new(Vec::with_capacity(CODE_CHECK_CHARS));
        encode_bits(&want, CODE_CHECK_CHARS, &mut want_chars);
        let got: Vec<u8> = vals[CODE_DATA_CHARS..].iter().map(|&v| ALPHABET[v as usize]).collect();
        let check_ok = bool::from(got.as_slice().ct_eq(want_chars.as_slice()));
        if !(padding_ok & check_ok) {
            bytes.zeroize();
            return Err(RecoveryCodeError::Checksum);
        }
        Ok(Self { bytes })
    }

    /// The raw 16 bytes, for tests and known-answer vectors.
    pub fn to_bytes(&self) -> Zeroizing<[u8; CODE_BYTES]> {
        Zeroizing::new(self.bytes)
    }
}

impl Drop for RecoveryCode {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

impl fmt::Debug for RecoveryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryCode(<redacted>)")
    }
}

/// First 30 bits of SHA-256(domain || code bytes), left-aligned in 4 bytes.
fn checksum_bits(code: &[u8; CODE_BYTES]) -> [u8; 4] {
    let mut h = Sha256::new();
    h.update(RECOVERY_CHECK_DOMAIN);
    h.update(code);
    let d = h.finalize();
    [d[0], d[1], d[2], d[3]]
}

/// Appends `n_chars` base32 characters taken from the big-endian bit string `data` (zero padded).
fn encode_bits(data: &[u8], n_chars: usize, out: &mut Vec<u8>) {
    let mut acc: u32 = 0;
    let mut nbits = 0u32;
    let mut it = data.iter();
    for _ in 0..n_chars {
        while nbits < 5 {
            match it.next() {
                Some(&b) => {
                    acc = (acc << 8) | b as u32;
                    nbits += 8;
                }
                None => {
                    acc <<= 8;
                    nbits += 8;
                }
            }
        }
        nbits -= 5;
        out.push(ALPHABET[((acc >> nbits) & 31) as usize]);
        acc &= (1 << nbits) - 1;
    }
}

fn wrap_ad(account_id: &str, header: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let mut ad = Vec::with_capacity(WRAP_AD_DOMAIN.len() + 8 + account_id.len() + header.len());
    ad.extend_from_slice(WRAP_AD_DOMAIN);
    push_lp(&mut ad, account_id)?;
    ad.extend_from_slice(header);
    Ok(ad)
}

fn derive_wrap_key(
    code: &RecoveryCode,
    salt: &[u8],
    m_kib: u32,
    t: u32,
    lanes: u8,
) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
    let params = Params::new(m_kib, t, lanes as u32, Some(KEY_LEN)).map_err(|_| CryptoError::Kdf)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; KEY_LEN]);
    // The password is the 16 raw code bytes, not the typed text, so formatting differences cannot matter.
    argon.hash_password_into(&code.bytes, salt, &mut *out).map_err(|_| CryptoError::Kdf)?;
    Ok(out)
}

/// Wraps `key` under `code` for `account_id`. 102 bytes; see `docs/SYNC_CRYPTO.md`.
pub fn wrap_data_key(account_id: &str, key: &DataKey, code: &RecoveryCode) -> Result<Vec<u8>, CryptoError> {
    let mut salt = [0u8; WRAP_SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    OsRng.try_fill_bytes(&mut salt).map_err(|_| CryptoError::Random)?;
    OsRng.try_fill_bytes(&mut nonce).map_err(|_| CryptoError::Random)?;
    wrap_with(account_id, key, code, &salt, &nonce, WRAP_M_COST_KIB, WRAP_T_COST, WRAP_LANES)
}

#[allow(clippy::too_many_arguments)]
fn wrap_with(
    account_id: &str,
    key: &DataKey,
    code: &RecoveryCode,
    salt: &[u8; WRAP_SALT_LEN],
    nonce: &[u8; NONCE_LEN],
    m_kib: u32,
    t: u32,
    lanes: u8,
) -> Result<Vec<u8>, CryptoError> {
    let mut blob = Vec::with_capacity(WRAP_BLOB_LEN);
    blob.push(WRAP_VERSION);
    blob.extend_from_slice(&m_kib.to_be_bytes());
    blob.extend_from_slice(&t.to_be_bytes());
    blob.push(lanes);
    blob.extend_from_slice(salt);
    blob.extend_from_slice(&key.id.to_be_bytes());
    debug_assert_eq!(blob.len(), WRAP_HEADER_LEN);
    let wk = derive_wrap_key(code, salt, m_kib, t, lanes)?;
    let ad = wrap_ad(account_id, &blob)?;
    let ct = XChaCha20Poly1305::new(Key::from_slice(&*wk))
        .encrypt(XNonce::from_slice(nonce), Payload { msg: &key.bytes, aad: &ad })
        .map_err(|_| CryptoError::Authentication)?;
    blob.extend_from_slice(nonce);
    blob.extend_from_slice(&ct);
    debug_assert_eq!(blob.len(), WRAP_BLOB_LEN);
    Ok(blob)
}

/// Opens a wrapped key blob with a (checksum-verified) recovery code. A wrong code, a blob for another
/// account and any modified byte all give [`CryptoError::Authentication`].
pub fn unwrap_data_key(account_id: &str, blob: &[u8], code: &RecoveryCode) -> Result<DataKey, CryptoError> {
    match blob.first() {
        None => return Err(CryptoError::Truncated),
        Some(&v) if v != WRAP_VERSION => return Err(CryptoError::UnsupportedVersion(v)),
        _ => {}
    }
    if blob.len() < WRAP_BLOB_LEN {
        return Err(CryptoError::Truncated);
    }
    if blob.len() > WRAP_BLOB_LEN {
        return Err(CryptoError::BadLength);
    }
    let m_kib = u32::from_be_bytes(blob[1..5].try_into().unwrap());
    let t = u32::from_be_bytes(blob[5..9].try_into().unwrap());
    let lanes = blob[9];
    if m_kib == 0 || m_kib > WRAP_MAX_M_COST_KIB || t == 0 || t > WRAP_MAX_T_COST || lanes == 0 || lanes > WRAP_MAX_LANES {
        return Err(CryptoError::WrapParameters);
    }
    let salt = &blob[10..10 + WRAP_SALT_LEN];
    let key_id = u32::from_be_bytes(blob[26..30].try_into().unwrap());
    let nonce = &blob[WRAP_HEADER_LEN..WRAP_HEADER_LEN + NONCE_LEN];
    let wk = derive_wrap_key(code, salt, m_kib, t, lanes)?;
    let ad = wrap_ad(account_id, &blob[..WRAP_HEADER_LEN])?;
    let pt = Zeroizing::new(
        XChaCha20Poly1305::new(Key::from_slice(&*wk))
            .decrypt(
                XNonce::from_slice(nonce),
                Payload { msg: &blob[WRAP_HEADER_LEN + NONCE_LEN..], aad: &ad },
            )
            .map_err(|_| CryptoError::Authentication)?,
    );
    let bytes: [u8; KEY_LEN] = pt.as_slice().try_into().map_err(|_| CryptoError::BadLength)?;
    Ok(DataKey::from_bytes(key_id, bytes))
}

// ------------------------------------------------------------------------------------------------
// Key store contract
// ------------------------------------------------------------------------------------------------

/// Where a device keeps the account data key(s). The real implementation is Swift work (an iCloud Keychain
/// item with `kSecAttrSynchronizable = true`, `kSecAttrAccessibleAfterFirstUnlock`, reached through a
/// plugin); on Windows and Linux there is no such store and the key comes from the recovery code.
///
/// Contract:
/// * Keys are per account id. A device may hold several keys for one account (after a rotation the old ones
///   are kept to read old records until the engine has re-encrypted everything).
/// * `put` stores a key under its id; putting an existing id replaces it. The most recently put key is the
///   *current* key, used to encrypt new records.
/// * `get` looks one key up by the id found in an envelope ([`envelope_key_id`]). `Ok(None)` means "this
///   device does not have it" (show "needs the key", keep the record). `Err` means the store itself failed
///   (locked Keychain, I/O) and the caller must not treat that as a missing key.
/// * `current` returns the key new records use, or `Ok(None)` if sync has no key on this device yet.
/// * `remove_all` forgets every key of an account. Implementations must not log or otherwise copy key bytes.
/// * Implementations must be safe to call from several threads.
pub trait KeyStore: Send + Sync {
    fn get(&self, account_id: &str, key_id: u32) -> Result<Option<DataKey>, KeyStoreError>;
    fn current(&self, account_id: &str) -> Result<Option<DataKey>, KeyStoreError>;
    fn put(&self, account_id: &str, key: &DataKey) -> Result<(), KeyStoreError>;
    fn remove_all(&self, account_id: &str) -> Result<(), KeyStoreError>;
}

/// The store itself failed (never "key not found", which is `Ok(None)`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("key store unavailable: {0}")]
pub struct KeyStoreError(pub String);

/// Process-memory store for tests and for a host that has no better place yet. Keys vanish with the process.
#[derive(Default)]
pub struct MemoryKeyStore {
    inner: Mutex<HashMap<String, Vec<DataKey>>>,
}

impl MemoryKeyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl KeyStore for MemoryKeyStore {
    fn get(&self, account_id: &str, key_id: u32) -> Result<Option<DataKey>, KeyStoreError> {
        let g = self.inner.lock().map_err(|_| KeyStoreError("poisoned".into()))?;
        Ok(g.get(account_id).and_then(|v| v.iter().find(|k| k.id == key_id)).cloned())
    }
    fn current(&self, account_id: &str) -> Result<Option<DataKey>, KeyStoreError> {
        let g = self.inner.lock().map_err(|_| KeyStoreError("poisoned".into()))?;
        Ok(g.get(account_id).and_then(|v| v.last()).cloned())
    }
    fn put(&self, account_id: &str, key: &DataKey) -> Result<(), KeyStoreError> {
        let mut g = self.inner.lock().map_err(|_| KeyStoreError("poisoned".into()))?;
        let v = g.entry(account_id.to_string()).or_default();
        v.retain(|k| k.id != key.id);
        v.push(key.clone());
        Ok(())
    }
    fn remove_all(&self, account_id: &str) -> Result<(), KeyStoreError> {
        let mut g = self.inner.lock().map_err(|_| KeyStoreError("poisoned".into()))?;
        g.remove(account_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::mem::ManuallyDrop;

    fn kat_key() -> DataKey {
        let mut b = [0u8; 32];
        for (i, x) in b.iter_mut().enumerate() {
            *x = i as u8;
        }
        DataKey::from_bytes(0x0102_0304, b)
    }
    fn kat_nonce() -> [u8; 24] {
        let mut n = [0u8; 24];
        for (i, x) in n.iter_mut().enumerate() {
            *x = 0xa0 + i as u8;
        }
        n
    }
    const CTX: ObjectContext<'static> = ObjectContext {
        account_id: "acct-1",
        kind: "outcome",
        object_id: "meeting-123",
        hlc: "0001700000000-00001-abcd1234",
    };
    const KAT_PLAINTEXT: &[u8] = b"hello skjald";
    // Produced by this implementation; see docs/SYNC_CRYPTO.md.
    const KAT_ENVELOPE_HEX: &str = "0101020304a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b72d896671d87dd7c70b0e41ed9228e799bb7f46d6b7100206e4836c57";
    const KAT_WRAP_HEX: &str = "01000080000000000301c0c1c2c3c4c5c6c7c8c9cacbcccdcecf01020304d0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e73746d28e1671d1f2b3e414651875a56bd51207e2eb7b184466b9608070db73c153b34266b894005c209385e17f1ae0d9";

    fn kat_code() -> RecoveryCode {
        let mut b = [0u8; 16];
        for (i, x) in b.iter_mut().enumerate() {
            *x = 0x10 + i as u8;
        }
        RecoveryCode::from_bytes(b)
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn round_trip_and_empty_plaintext() {
        let k = DataKey::generate(7).unwrap();
        for pt in [&b""[..], b"x", &vec![0xabu8; 100_000][..]] {
            let e = seal(&k, &CTX, pt).unwrap();
            assert_eq!(e.len(), HEADER_LEN + pt.len() + TAG_LEN);
            assert_eq!(envelope_key_id(&e).unwrap(), 7);
            assert_eq!(open(&k, &CTX, &e).unwrap().as_slice(), pt);
        }
    }

    #[test]
    fn tampering_any_byte_is_detected() {
        let k = kat_key();
        let e = seal(&k, &CTX, b"some secret outcome text").unwrap();
        for i in 0..e.len() {
            let mut bad = e.clone();
            bad[i] ^= 0x01;
            let r = open(&k, &CTX, &bad);
            assert!(r.is_err(), "flip at byte {i} was accepted");
            match i {
                0 => assert!(matches!(r, Err(CryptoError::UnsupportedVersion(_)))),
                1..=4 => assert!(matches!(r, Err(CryptoError::WrongKey { .. }))),
                _ => assert_eq!(r.unwrap_err(), CryptoError::Authentication),
            }
        }
    }

    #[test]
    fn truncation_and_extension() {
        let k = kat_key();
        let e = seal(&k, &CTX, b"abc").unwrap();
        for n in 0..MIN_ENVELOPE_LEN {
            assert!(matches!(open(&k, &CTX, &e[..n]), Err(CryptoError::Truncated)), "len {n}");
        }
        // Cutting into the ciphertext or tag, or appending, fails authentication.
        assert_eq!(open(&k, &CTX, &e[..e.len() - 1]).unwrap_err(), CryptoError::Authentication);
        let mut longer = e.clone();
        longer.push(0);
        assert_eq!(open(&k, &CTX, &longer).unwrap_err(), CryptoError::Authentication);
        assert_eq!(open(&k, &CTX, &[]).unwrap_err(), CryptoError::Truncated);
    }

    #[test]
    fn oversize_is_rejected() {
        let k = kat_key();
        let mut huge = vec![0u8; MAX_ENVELOPE_LEN + 1];
        huge[0] = ENVELOPE_VERSION;
        assert_eq!(open(&k, &CTX, &huge).unwrap_err(), CryptoError::BadLength);
        assert_eq!(envelope_key_id(&huge).unwrap_err(), CryptoError::BadLength);
    }

    #[test]
    fn unsupported_version() {
        let k = kat_key();
        let mut e = seal(&k, &CTX, b"abc").unwrap();
        e[0] = 2;
        assert_eq!(open(&k, &CTX, &e).unwrap_err(), CryptoError::UnsupportedVersion(2));
        assert_eq!(envelope_key_id(&e).unwrap_err(), CryptoError::UnsupportedVersion(2));
    }

    #[test]
    fn wrong_associated_data_fails_for_each_field() {
        let k = kat_key();
        let e = seal(&k, &CTX, b"payload").unwrap();
        let variants = [
            ObjectContext { account_id: "acct-2", ..CTX },
            ObjectContext { kind: "notes", ..CTX },
            ObjectContext { object_id: "meeting-124", ..CTX },
            ObjectContext { hlc: "0001700000000-00002-abcd1234", ..CTX },
        ];
        for v in &variants {
            assert_eq!(open(&k, v, &e).unwrap_err(), CryptoError::Authentication);
        }
        // Field boundaries are length-prefixed: moving a character between fields is not the same context.
        let a = seal(&k, &ObjectContext { account_id: "ab", kind: "c", ..CTX }, b"p").unwrap();
        assert!(open(&k, &ObjectContext { account_id: "a", kind: "bc", ..CTX }, &a).is_err());
    }

    #[test]
    fn invalid_context_is_refused() {
        let k = kat_key();
        let long = "x".repeat(MAX_CONTEXT_FIELD_LEN + 1);
        for bad in [
            ObjectContext { account_id: "", ..CTX },
            ObjectContext { kind: "", ..CTX },
            ObjectContext { object_id: "", ..CTX },
            ObjectContext { hlc: "", ..CTX },
            ObjectContext { object_id: &long, ..CTX },
        ] {
            assert_eq!(seal(&k, &bad, b"x").unwrap_err(), CryptoError::InvalidContext);
        }
    }

    #[test]
    fn wrong_key() {
        let k1 = DataKey::generate(1).unwrap();
        let k2 = DataKey::generate(2).unwrap();
        let k1_other = DataKey::generate(1).unwrap(); // same id, different bytes
        let e = seal(&k1, &CTX, b"payload").unwrap();
        assert_eq!(open(&k2, &CTX, &e).unwrap_err(), CryptoError::WrongKey { expected: 1, supplied: 2 });
        assert_eq!(open(&k1_other, &CTX, &e).unwrap_err(), CryptoError::Authentication);
    }

    #[test]
    fn errors_do_not_leak_plaintext() {
        let k = kat_key();
        let secret = "TOP-SECRET-MARKER-9f3a";
        let e = seal(&k, &CTX, secret.as_bytes()).unwrap();
        let mut bad = e.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        let err = open(&k, &CTX, &bad).unwrap_err();
        assert!(!format!("{err} {err:?}").contains(secret));
        assert!(!format!("{k:?}").contains("0, 1, 2"));
        assert!(format!("{k:?}").contains("redacted"));
    }

    #[test]
    fn nonces_are_unique_and_ciphertext_differs() {
        let k = kat_key();
        let mut nonces = HashSet::new();
        let mut cts = HashSet::new();
        for _ in 0..50_000 {
            let e = seal(&k, &CTX, b"same plaintext").unwrap();
            assert!(nonces.insert(e[5..29].to_vec()), "nonce repeated");
            cts.insert(e[29..].to_vec());
        }
        assert_eq!(cts.len(), 50_000);
    }

    #[test]
    fn rotation_moves_object_to_new_key() {
        let old = DataKey::generate(1).unwrap();
        let new = DataKey::generate(2).unwrap();
        let e = seal(&old, &CTX, b"keep me").unwrap();
        let r = rotate(&old, &new, &CTX, &e).unwrap();
        assert_eq!(envelope_key_id(&r).unwrap(), 2);
        assert_eq!(open(&new, &CTX, &r).unwrap().as_slice(), b"keep me");
        assert!(open(&old, &CTX, &r).is_err());
        assert_eq!(rotate(&old, &old, &CTX, &e).unwrap_err(), CryptoError::SameKeyId);
        assert_eq!(rotate(&new, &old, &CTX, &e).unwrap_err(), CryptoError::WrongKey { expected: 1, supplied: 2 });
        let other = ObjectContext { object_id: "meeting-999", ..CTX };
        assert_eq!(rotate(&old, &new, &other, &e).unwrap_err(), CryptoError::Authentication);
    }

    #[test]
    fn key_is_zeroized_on_drop() {
        let key = DataKey::from_bytes(9, [0x5a; 32]);
        let mut slot = ManuallyDrop::new(key);
        assert_eq!(slot.bytes, [0x5a; 32]);
        // SAFETY: dropped exactly once; the storage stays valid, we only read it back.
        unsafe { ManuallyDrop::drop(&mut slot) };
        assert_eq!(slot.bytes, [0u8; 32]);

        let code = RecoveryCode::from_bytes([0x33; 16]);
        let mut slot = ManuallyDrop::new(code);
        unsafe { ManuallyDrop::drop(&mut slot) };
        assert_eq!(slot.bytes, [0u8; 16]);
    }

    #[test]
    fn key_equality_is_by_value() {
        assert_eq!(kat_key(), kat_key());
        assert_ne!(kat_key(), DataKey::from_bytes(0x0102_0304, [0; 32]));
        assert_ne!(kat_key(), DataKey::from_bytes(1, kat_key().bytes));
    }

    // ---- recovery code ----

    #[test]
    fn recovery_code_format_and_round_trip() {
        for _ in 0..200 {
            let c = RecoveryCode::generate().unwrap();
            let text = c.display();
            assert_eq!(text.len(), 32 + 7);
            let groups: Vec<&str> = text.split('-').collect();
            assert_eq!(groups.len(), 8);
            assert!(groups.iter().all(|g| g.len() == 4));
            assert!(text.bytes().all(|b| b == b'-' || ALPHABET.contains(&b)));
            let back = RecoveryCode::parse(&text).unwrap();
            assert_eq!(back.bytes, c.bytes);
            // Lenient input: lower case, no hyphens, extra spaces.
            let sloppy = text.replace('-', " ").to_lowercase();
            assert_eq!(RecoveryCode::parse(&sloppy).unwrap().bytes, c.bytes);
        }
    }

    #[test]
    fn recovery_code_ambiguous_letters_are_normalised() {
        let c = kat_code();
        let text = c.display().to_string();
        let swapped = text.replace('0', "O").replace('1', "l");
        assert_eq!(RecoveryCode::parse(&swapped).unwrap().bytes, c.bytes);
    }

    #[test]
    fn recovery_code_every_single_character_typo_is_detected() {
        let c = kat_code();
        let text = c.display().to_string();
        let chars: Vec<char> = text.chars().collect();
        let mut n = 0;
        for (i, &orig) in chars.iter().enumerate() {
            if orig == '-' {
                continue;
            }
            for &a in ALPHABET.iter() {
                let a = a as char;
                if a == orig {
                    continue;
                }
                let mut t = chars.clone();
                t[i] = a;
                let t: String = t.into_iter().collect();
                assert_eq!(RecoveryCode::parse(&t).unwrap_err(), RecoveryCodeError::Checksum, "{t}");
                n += 1;
            }
        }
        assert_eq!(n, 32 * 31);
    }

    #[test]
    fn recovery_code_transpositions_length_and_characters() {
        let c = kat_code();
        let text = c.display().to_string();
        let plain: Vec<char> = text.chars().filter(|c| *c != '-').collect();
        for i in 0..plain.len() - 1 {
            if plain[i] == plain[i + 1] {
                continue;
            }
            let mut t = plain.clone();
            t.swap(i, i + 1);
            let t: String = t.into_iter().collect();
            assert_eq!(RecoveryCode::parse(&t).unwrap_err(), RecoveryCodeError::Checksum);
        }
        assert_eq!(RecoveryCode::parse("").unwrap_err(), RecoveryCodeError::BadLength);
        assert_eq!(RecoveryCode::parse(&text[..text.len() - 1]).unwrap_err(), RecoveryCodeError::BadLength);
        assert_eq!(RecoveryCode::parse(&format!("{text}0")).unwrap_err(), RecoveryCodeError::BadLength);
        assert_eq!(
            RecoveryCode::parse(&text.replacen(&text[..1], "U", 1)).unwrap_err(),
            RecoveryCodeError::BadCharacter(1)
        );
        assert_eq!(RecoveryCode::parse("é").unwrap_err(), RecoveryCodeError::BadCharacter(1));
    }

    #[test]
    fn recovery_code_nonzero_padding_bits_are_rejected() {
        // Character 26 carries 3 data bits and 2 padding bits; set a padding bit, keep the checksum.
        let c = kat_code();
        let mut chars: Vec<u8> = c.display().replace('-', "").into_bytes();
        let v = ALPHABET.iter().position(|&a| a == chars[25]).unwrap();
        chars[25] = ALPHABET[v ^ 1];
        let t = String::from_utf8(chars).unwrap();
        assert_eq!(RecoveryCode::parse(&t).unwrap_err(), RecoveryCodeError::Checksum);
    }

    #[test]
    fn wrap_unwrap_round_trip_and_failures() {
        let k = DataKey::generate(42).unwrap();
        let code = RecoveryCode::generate().unwrap();
        let blob = wrap_data_key("acct-1", &k, &code).unwrap();
        assert_eq!(blob.len(), WRAP_BLOB_LEN);
        let back = unwrap_data_key("acct-1", &blob, &code).unwrap();
        assert_eq!(back, k);

        // A different, well-formed code.
        let other = RecoveryCode::generate().unwrap();
        assert_eq!(unwrap_data_key("acct-1", &blob, &other).unwrap_err(), CryptoError::Authentication);
        // Another account.
        assert_eq!(unwrap_data_key("acct-2", &blob, &code).unwrap_err(), CryptoError::Authentication);
        // Two wraps of one key differ (random salt and nonce).
        assert_ne!(blob, wrap_data_key("acct-1", &k, &code).unwrap());
    }

    #[test]
    fn wrap_tamper_every_byte_and_lengths() {
        let k = kat_key();
        let code = kat_code();
        let blob = wrap_data_key("acct-1", &k, &code).unwrap();
        for i in 0..blob.len() {
            let mut bad = blob.clone();
            bad[i] ^= 0x01;
            // Bytes 1..10 are the KDF parameters: a flip there is either out of range or fails the tag.
            assert!(unwrap_data_key("acct-1", &bad, &code).is_err(), "flip at {i}");
        }
        assert_eq!(unwrap_data_key("acct-1", &blob[..blob.len() - 1], &code).unwrap_err(), CryptoError::Truncated);
        assert_eq!(unwrap_data_key("acct-1", &[], &code).unwrap_err(), CryptoError::Truncated);
        let mut longer = blob.clone();
        longer.push(0);
        assert_eq!(unwrap_data_key("acct-1", &longer, &code).unwrap_err(), CryptoError::BadLength);
        let mut v2 = blob.clone();
        v2[0] = 9;
        assert_eq!(unwrap_data_key("acct-1", &v2, &code).unwrap_err(), CryptoError::UnsupportedVersion(9));
    }

    #[test]
    fn wrap_refuses_hostile_kdf_parameters() {
        let code = kat_code();
        let mut blob = wrap_data_key("acct-1", &kat_key(), &code).unwrap();
        blob[1..5].copy_from_slice(&u32::MAX.to_be_bytes()); // ~4 TiB of memory
        assert_eq!(unwrap_data_key("acct-1", &blob, &code).unwrap_err(), CryptoError::WrapParameters);
    }

    // ---- known answers ----

    #[test]
    fn known_answer_envelope() {
        let env = seal_with_nonce(&kat_key(), &CTX, KAT_PLAINTEXT, &kat_nonce()).unwrap();
        assert_eq!(hex(&env), KAT_ENVELOPE_HEX);
        let bytes: Vec<u8> = (0..KAT_ENVELOPE_HEX.len() / 2)
            .map(|i| u8::from_str_radix(&KAT_ENVELOPE_HEX[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        assert_eq!(open(&kat_key(), &CTX, &bytes).unwrap().as_slice(), KAT_PLAINTEXT);
    }

    #[test]
    fn known_answer_recovery_code_and_wrap() {
        assert_eq!(kat_code().display().as_str(), KAT_CODE_TEXT);
        let salt: [u8; 16] = core::array::from_fn(|i| 0xc0 + i as u8);
        let nonce: [u8; 24] = core::array::from_fn(|i| 0xd0 + i as u8);
        let w = wrap_with("acct-1", &kat_key(), &kat_code(), &salt, &nonce, WRAP_M_COST_KIB, WRAP_T_COST, WRAP_LANES)
            .unwrap();
        assert_eq!(hex(&w), KAT_WRAP_HEX);
        let k = unwrap_data_key("acct-1", &w, &RecoveryCode::parse(KAT_CODE_TEXT).unwrap()).unwrap();
        assert_eq!(k, kat_key());
    }
    const KAT_CODE_TEXT: &str = "208H-44RM-2MB1-E60S-38DH-R78Y-3WMV-HMQQ";

    // ---- key store ----

    #[test]
    fn memory_key_store_contract() {
        let s = MemoryKeyStore::new();
        assert!(s.current("a").unwrap().is_none());
        assert!(s.get("a", 1).unwrap().is_none());
        let k1 = DataKey::generate(1).unwrap();
        let k2 = DataKey::generate(2).unwrap();
        s.put("a", &k1).unwrap();
        s.put("a", &k2).unwrap();
        assert_eq!(s.current("a").unwrap().unwrap(), k2);
        assert_eq!(s.get("a", 1).unwrap().unwrap(), k1);
        assert!(s.get("b", 1).unwrap().is_none());
        // Re-putting an old id replaces it and makes it current.
        s.put("a", &k1).unwrap();
        assert_eq!(s.current("a").unwrap().unwrap().id(), 1);
        s.remove_all("a").unwrap();
        assert!(s.current("a").unwrap().is_none());
    }

    #[test]
    fn store_driven_decrypt_flow() {
        let s = MemoryKeyStore::new();
        let old = DataKey::generate(1).unwrap();
        s.put("acct-1", &old).unwrap();
        let e = seal(&s.current("acct-1").unwrap().unwrap(), &CTX, b"x").unwrap();
        let key = s.get("acct-1", envelope_key_id(&e).unwrap()).unwrap().unwrap();
        assert_eq!(open(&key, &CTX, &e).unwrap().as_slice(), b"x");
        // A key id the device lacks is "needs the key", not an error from the store.
        let foreign = seal(&DataKey::generate(99).unwrap(), &CTX, b"x").unwrap();
        assert!(s.get("acct-1", envelope_key_id(&foreign).unwrap()).unwrap().is_none());
    }
}
