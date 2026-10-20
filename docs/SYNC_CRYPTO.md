# Sync encryption (T-28): byte formats, parameters, threat model

Status: implemented as a dormant library (`skjald-core/src/sync/crypto.rs`), not yet used by the app. This
document is the specification a second implementation (Swift, TypeScript) must match, and the statement of
what the design does and does not protect. It follows `docs/SYNC_DESIGN.md` section 8 and the sync contract v4
(PR #154), and records where it deliberately differs.

All integers are big endian. "lp(x)" means a 4-byte length followed by the UTF-8 bytes of `x`.

## 1. Primitives

| Purpose | Primitive | Crate (RustCrypto, pure Rust) |
|---|---|---|
| Record and key-wrap encryption | XChaCha20-Poly1305 (24-byte nonce, 16-byte tag) | `chacha20poly1305` 0.10 |
| Recovery-code key derivation | Argon2id, version 0x13 | `argon2` 0.5 |
| Recovery-code checksum | SHA-256 | `sha2` 0.10 |
| Randomness | operating-system CSPRNG (`getrandom` via `rand::rngs::OsRng`) | `rand` 0.8 |
| Memory clearing, constant-time compare | `zeroize`, `subtle` | |

No custom primitives. The design asks for an external crypto review before launch; unit tests are not a
substitute for it.

## 2. Keys

* **Account data key (ADK):** 32 random bytes from the OS CSPRNG, generated on the first device that turns
  sync on. It is never sent anywhere unwrapped. In memory it is zeroized on drop.
* **Key id:** a 32-bit number chosen by the client (random, or a counter) that names an ADK. Records carry
  the id of the key they were encrypted under, so a device holding several keys (after a rotation) can pick
  the right one, and a device without the key can say "needs the key" and keep the record.
* One key encrypts everything. **Per-meeting subkeys (design OPEN K3) are not implemented:** they would not
  enable crypto-erase (they are derived) and add little. Decision recorded here for the owner.
* Rotation (design OPEN K4: on demand only): generate a new ADK with a new key id, re-encrypt every object
  with `rotate`, push, then drop the old key once the server has acknowledged all objects. The helper is a
  pure function: open under the old key, seal under the new key with the same context.

Where the ADK lives on a device is outside this module: the `KeyStore` trait documents the contract (per
account, several keys, one current, "absent" is distinct from "store failed"). The intended Apple
implementation is an iCloud Keychain item (`kSecAttrSynchronizable = true`,
`kSecAttrAccessibleAfterFirstUnlock`); on Windows and Linux the key comes from the recovery code.

## 3. Record envelope (version 1)

```
offset  size  field
0       1     version = 0x01
1       4     key id (u32)
5       24    nonce, fresh random bytes for every encryption
29      n+16  XChaCha20-Poly1305 ciphertext of the n-byte plaintext, then the 16-byte tag
```

Minimum length 45 bytes (empty plaintext). Maximum accepted 16 MiB. Anything shorter than 45 bytes is
"truncated"; a version other than 1 is "unsupported version"; both are reported before any decryption.

**Associated data (AD)**, so that a server cannot move a record to another object, replay it under another
kind, account or clock value, or strip the key id:

```
"skjald/sync/record/v1" 0x00 | version (1) | key id (4) | lp(account_id) | lp(kind) | lp(object_id) | lp(hlc)
```

Each of the four strings must be 1 to 1024 bytes. `hlc` is the exact string sent to the server (contract
section 4.1). Length prefixes make the field boundaries unambiguous.

**Nonces.** 24 random bytes per encryption, never reused by construction (collision probability is
negligible, about 2^-96 for 2^32 messages under one key). No counter state is kept, which is the reason for
XChaCha over 12-byte-nonce ciphers (design K2). The contract draft says "nonce(12)"; it must be corrected to
24 and the per-record overhead to 1 + 4 + 24 + 16 = 45 bytes.

**Errors.** Distinct, plaintext-free: `UnsupportedVersion`, `Truncated`, `BadLength`, `WrongKey` (the
envelope's key id is not the supplied key's id: a lookup problem, not an attack), `InvalidContext`,
and `Authentication`. A wrong key with a matching id, a wrong context (account, kind, object id, hlc) and
any modified ciphertext, nonce or tag are all `Authentication`: an AEAD cannot, and should not, tell them
apart. A modified key id is `WrongKey` or, if it happens to name another held key, `Authentication`. A
modified version byte is `UnsupportedVersion`.

### Known-answer vectors

Inputs: key bytes `00 01 02 ... 1f` with key id `0x01020304`; nonce bytes `a0 a1 ... b7`; account id
`acct-1`; kind `outcome`; object id `meeting-123`; hlc `0001700000000-00001-abcd1234`; plaintext
`hello skjald` (12 bytes).

Expected envelope (hex, 57 bytes):

```
0101020304a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b72d896671d87dd7c70b0e41ed9228e799bb7f46d6b7100206e4836c57
```

An implementation must both produce this with the given nonce and open it with the given key and context.
The vector was produced by this implementation, not by an independent one; the cipher itself is the
standard XChaCha20-Poly1305 construction (HChaCha20 subkey from the first 16 nonce bytes, then
ChaCha20-Poly1305 with a 12-byte nonce of 4 zero bytes followed by the last 8 nonce bytes), so any
conforming library must agree. A second implementation checking against it is the independent test.

## 4. Recovery code

**Purpose:** the only way back in when every device and the iCloud Keychain are gone. 128 random bits from
the OS CSPRNG, shown once.

**Text form:** Crockford base32 alphabet `0123456789ABCDEFGHJKMNPQRSTVWXYZ` (no I, L, O, U). The 16 bytes
are written as 26 characters (130 bits, the last 2 bits zero), followed by 6 checksum characters, 32
characters in total, displayed as 8 groups of 4 separated by `-`.

**Checksum:** the first 30 bits of `SHA-256("skjald/recovery-check/v1" 0x00 | the 16 code bytes)`, written as
6 characters. Detects every single-character substitution (tested exhaustively) and, with probability
1 - 2^-30, any other mistake.

**Reading a typed code:** ignore case, spaces and hyphens; read `O` as `0` and `I`, `L` as `1`. Then require
exactly 32 characters from the alphabet (`BadLength`, `BadCharacter`), zero padding bits, and a matching
checksum (compared in constant time) (`Checksum`). **All of this happens before the Argon2id derivation**, so
a typo is reported instantly and costs no KDF work.

**Wrapping the ADK.** `wrapKey = Argon2id(password = the 16 raw code bytes, salt = 16 random bytes,
m = 32768 KiB, t = 3, p = 1, output 32 bytes)`. Parameters were chosen to fit comfortably in an iPhone app
(and an extension) in memory and well under a second; the code carries 128 bits, so the KDF is defence in
depth, not the primary protection. They are stored in the blob and can be raised in a later version.

```
offset  size  field
0       1     version = 0x01
1       4     Argon2 memory cost in KiB (u32)
5       4     Argon2 passes (u32)
9       1     Argon2 lanes
10      16    salt
26      4     key id of the wrapped ADK (u32)
30      24    nonce (random)
54      48    XChaCha20-Poly1305 ciphertext of the 32-byte ADK (32) + tag (16)
```

Total 102 bytes. AD: `"skjald/recovery-wrap/v1" 0x00 | lp(account_id) | bytes 0..30 of the blob`. So the
blob is bound to the account and to its own parameters, salt and key id. When reading a blob, parameters above
256 MiB, 10 passes or 4 lanes are refused (`WrapParameters`) before any work: the blob may come from a
server or a file and must not be able to demand gigabytes.

A wrong code, a blob of another account and any modified byte fail with `Authentication`.

Known-answer vector: code bytes `10 11 12 ... 1f` (text `208H-44RM-2MB1-E60S-38DH-R78Y-3WMV-HMQQ`), ADK as in section 3,
account `acct-1`, salt `c0 ... cf`, nonce `d0 ... e7`, the default parameters above. Expected blob (hex, 102
bytes):

```
01000080000000000301c0c1c2c3c4c5c6c7c8c9cacbcccdcecf01020304d0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e73746d28e1671d1f2b3e414651875a56bd51207e2eb7b184466b9608070db73c153b34266b894005c209385e17f1ae0d9
```

## 5. What the server (and an attacker holding only server data) can and cannot see

Cannot: the content of any record (titles, tags, outcomes, ticks, notes, transcript text), the data key, the
recovery code. The server is never given the key. **It does hold one blob derived from it**: the data key wrapped
under the recovery code (section 4), kept on the service as the account's keyring. That blob is ciphertext under
a key derived from a 128-bit code; see "The server copy of the wrapped key" below, which is **pending counsel
(legal brief item 32)**.

Can see (and counsel should read this list as the privacy statement's truth):

* the account id, object ids (`meeting-<uuid>`, `<meetingId>/<kind>`), the kind of every record, and the
  hlc (including its wall-clock part) and deletion flag. Together these reveal **how many meetings** a
  person has, **when** they were worked on (a new meeting's first record arrives shortly after it ends),
  which kinds exist for each (for example that a meeting has notes or an outcome), and when things are
  edited or deleted;
* the **size** of each ciphertext (plaintext length + 45 bytes), which reveals roughly how long a
  transcript or outcome is. Records are not padded and not compressed in v1;
* the device name, if the contract's device list keeps it in the clear;
* IP addresses and request timing, as for any online service.

Limits of the guarantee:

* Integrity and context binding hold for a single record. The server can still **withhold** records, serve
  an **older** version of an object (rollback to a record that was valid at the time), or delete objects. It
  cannot forge or alter one, or move one between objects. Detecting rollback and omission is the sync
  engine's job (hlc comparison, cursors), not this module's.
* A device that holds the key can read everything; a compromised device or a leaked recovery code exposes
  all data encrypted under that key. Rotation (on demand) re-encrypts for the future but cannot recall
  ciphertext a server has already stored under the old key, and anyone who kept the old ciphertext and the old
  key can still read it.
* **The server copy of the wrapped key (OPEN K1, decided by the owner: KEEP; pending counsel, brief item 32).**
  An earlier version of this document said "do not store it on the server in v1". That is not what the code
  does and the owner has decided to keep what the code does. Exactly:
  * *Where.* The engine sends the 102-byte blob of section 4 to the service with `PUT /v1/sync/keyring`
    (`{keyringVersion, wrappedKeyBlobs: [{keyId, wrapped: base64}]}`) when the first device turns sync on
    (`Engine::enable`) and again whenever the person makes a new recovery code (`create_recovery_code`, which
    replaces the keyring and so ends the old code). The service keeps it in the account's sync state
    (`sync_state.keyring`). A new device reads it with `GET /v1/sync/keyring` and opens it with the typed
    recovery code. Devices on one Apple ID get the key from iCloud Keychain and never need it.
  * *What the server can do with it.* Store, return it to any device of the account, hand it to anyone who
    obtains the account's access (or compels the operator), and try to guess codes against it offline. It cannot
    read data from it without the code, and cannot alter it undetected (the AEAD binds the blob to the account,
    its parameters, salt and key id).
  * *How strong it is.* Exactly the strength of the code: 128 random bits (about 3.4e38 possibilities) through
    Argon2id (m = 32 MiB, t = 3, p = 1, stored in the blob). Brute force over 2^128 is not feasible with any
    KDF cost; the KDF is defence in depth against a code that turns out to have less entropy than intended
    (a mistyped or low-quality random source). A person who writes the code somewhere an attacker can also read
    it has given away the key together with this blob.
  * *Who it serves.* A person who lost every device and the Keychain but kept the code. Without the server
    copy they would lose everything even with the code written down; with it, the code alone is enough.
  * *Deletion.* "Delete my synced copy" and account deletion erase the keyring with the rest of the account's
    sync state; a new code replaces it.
  * *Pending counsel.* Counsel is asked (SYNC_LEGAL_BRIEF items 30 and 32) whether storing a
    recovery-code-wrapped key keeps the position that the service cannot read the data. Until they answer, the
    privacy wording must say the service stores an encrypted copy of the key that only the recovery code opens.
  * *Removal path, if the server copy is dropped.* Behaviour changes in four places: `Engine::enable` and
    `create_recovery_code` stop calling `put_keyring` and instead return the blob for the host to offer as a
    saved file (the module already produces it and can open it); a new device without Keychain asks for the
    code **and** the file instead of the code alone (`restore_key` reads the blob from the file, not
    `get_keyring`); `Engine::restore_with_code` and the "needs recovery code" decision (`get_keyring` returning
    something) have to learn "account has data but no keyring"; and the service drops `PUT/GET /v1/sync/keyring`
    (`wrappedKeyBlobs`). Nothing in the record format or the wrap format changes. The cost is the case above: a
    person who loses every device and the Keychain and has the code but not the file loses their synced data.
* Key loss: all devices, the Keychain and the code gone means the data is unrecoverable. By design.
* Zeroization is best effort: key and plaintext buffers owned by this module are cleared on drop;
  copies the operating system, the allocator, swap or a dependency make internally may not be.
* The nonce is random: security relies on the OS random number generator being sound.
* Nothing here protects local storage. The local database is plain SQLite (see `docs/ENCRYPTION.md`).
