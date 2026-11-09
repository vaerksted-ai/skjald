# Encryption at rest

Status: design note and decision record. Nothing here is app-level encryption; Skjald relies on the
operating system and says so only when it has checked.

## What is protected today

| Platform | What encrypts | Skjald's part |
|---|---|---|
| iPhone / iPad | iOS Data Protection. Each file has a class; the file key is wrapped by a key derived from the passcode and the device. Without a passcode the key is protected only by the device, so an attacker with the hardware gets in. | At launch, and each time the processing record is built, `data_protection` sets `completeUntilFirstUserAuthentication` on everything under the app data directory (SQLite db, `-wal`, `-shm`, meetings, recordings, `metadata.json`, checkpoints; `models/` is skipped) and reads the class back. Idempotent; errors are logged and never stop the app. |
| Mac | FileVault (APFS volume encryption). | `fdesetup isactive` is read for the processing record. Skjald does not turn FileVault on. |
| Windows / Linux | BitLocker / LUKS if the user set them up. | Nothing is probed; the record claims nothing. |

Why `completeUntilFirstUserAuthentication` and not `complete`: with `complete` the file key is
discarded about ten seconds after the screen locks, and a recording that keeps writing a checkpoint
with the phone in a pocket would fail to open or write files. It is also iOS's default class for
app files, so setting it explicitly changes nothing for new files; it fixes up anything that was
given another class (a restored backup, an older build) and gives us a read-back to verify.

### The entitlement alternative

`com.apple.developer.default-data-protection` sets the class new files get. Not applied:
it only repeats the system default (`completeUntilFirstUserAuthentication`), it adds a capability to
the App ID and provisioning profile (a place for signing to break, notably on a free Personal Team),
and it does not touch existing files. The explicit pass is the simpler of the two.

### What the processing record says

`encryptedAtRest` is `true` only when shown:

- Mac: FileVault is on. `encryptedAtRestBy = "fileVault"`.
- iPhone / iPad: a passcode is set **and** the protection pass read the class back on every file
  (`"dataProtection"`).
- `false` (`"passcode"`) when iOS says no passcode is set. Settings says: "Set a passcode so iOS can
  encrypt what is stored on this iPhone."
- `null` otherwise (probe failed, the Simulator, a read-back that did not match). The UI says nothing.

Passcode semantics: the check is `LAContext.canEvaluatePolicy(.deviceOwnerAuthentication)`. That policy
is satisfied by passcode or biometrics, but Face ID and Touch ID cannot be enrolled without a passcode,
so `true` means a passcode is set. It fails with `LAError.passcodeNotSet` exactly when none is; any other
failure is "unknown", never "no passcode". The check says that a passcode exists, not that it is strong
(a 4-digit code is brute-forceable by someone with the unlocked-after-boot device and a tool; the
Secure Enclave rate-limits guesses, which is most of the protection).

`appLevelEncryption` stays `false`.

## Backups (decision: unchanged)

Meeting folders and the database are included in iCloud and iTunes/Finder backups (the default).
`isExcludedFromBackup` would keep recordings out of Apple's servers and out of a Mac's backup, which
some users would want. It is not set, because exclusion is silent data loss: on a new phone or after
a restore the app would come back with its database but no audio, or empty. The tradeoff:

- Included (today): a restore brings everything back. Encrypted backups (Finder, "Encrypt local
  backup") and iCloud (encrypted in transit and at rest; end-to-end only with Advanced Data
  Protection) hold the recordings. A forensic copy of an *unencrypted* local backup contains the audio
  and transcripts in the clear.
- Excluded: smaller backups and no copy of the audio in iCloud, but restore loses it. Would need a
  setting ("Keep recordings out of backups"), a visible warning about restore, and a decision on the
  database separately (excluding the DB loses everything; excluding only audio keeps the transcripts).

Recommendation: leave as is; if wanted, add the audio-only option as an explicit, off-by-default
setting with that warning. Not built here.

## Threat model

| Threat | Today | Notes |
|---|---|---|
| Lost iPhone, passcode set, locked | Protected. Before first unlock after boot the class key is unavailable. After first unlock, files are readable only to code running on the device (an attacker needs the passcode or an exploit). | The `completeUntilFirstUserAuthentication` tradeoff: a phone that has been unlocked once since boot and is then found *locked* is protected by the lock screen and the OS, not by file encryption. |
| Lost iPhone, no passcode | Not protected in any useful way. The record says so. | The key does not depend on a secret, so the data is readable by anyone who can attach to the device. |
| Stolen Mac, locked or off, FileVault on | Protected. | |
| Stolen Mac, FileVault off | Not protected; the record says "The disk is not encrypted". | |
| Stolen *unlocked* Mac (or malware as the user) | Not protected. FileVault does nothing once mounted; the DB is a plain file. | App-level encryption with a Keychain key helps only if the key requires user presence, which a recording app cannot use while capturing. |
| Forensic backup | Depends on how the backup is protected (see above). | Local backups are unencrypted by default on Finder unless the user sets a password. |
| Another app on the same device | Protected by the sandbox on iOS; on Mac, other apps run as the same user can read the files unless the OS prompts (Files and Folders for some locations). | |

## App-level encryption: SQLCipher plus per-file AES-GCM with a Keychain key

What it would add:

- Protection when the OS layer does not apply: a Mac without FileVault, a phone without a passcode
  (but see below), a plaintext backup, a file copied off the device, an unlocked-but-sandboxed attacker
  reading the database file.
- A claim Skjald can verify itself, independent of OS settings.

What it costs:

- **Key custody.** The key lives in the Keychain. A key that cannot be recovered is permanent data
  loss: a restore to another device (Keychain items synced or not), a reinstall, a Keychain reset, an
  iCloud Keychain failure. Backups of the data without the key are unreadable by design, which also
  breaks the "restore brings everything back" property above. A recovery key shown once is a support
  burden.
- **A key that works while locked.** Recording runs with the phone locked, so the Keychain item must be
  `AfterFirstUnlock`; at that level the key protects against almost the same adversary as
  `completeUntilFirstUserAuthentication`. On a phone without a passcode the Keychain protects nothing
  either. So on iOS the gain is small.
- **Performance during recording.** Checkpoint audio is written continuously; AES-GCM is cheap on Apple
  silicon (hardware AES), but AVAssetWriter writes its own file and cannot be fed through a cipher; the
  audio would have to be encrypted after the fact (a window of plaintext) or the writer replaced with a
  custom container. Playback and ffmpeg/Whisper re-transcription need the decrypted audio, i.e. a
  temp file or a decrypting reader. Mac uses ffmpeg, which would need a pipe or temp file.
- **SQLCipher.** Replaces the sqlx SQLite build with a SQLCipher one (a native dependency across five
  targets: macOS, iOS, Windows, Linux, plus the sidecar-free iOS static library, which already has
  duplicate-symbol sensitivities). Migrating an existing plaintext database means
  `sqlcipher_export` to a new file and a swap; a crash in the middle must leave the old file intact. Every
  other tool that opens the DB (the local API, exports, the erasure and retention code, FTS) goes
  through the same pool, so they work, but sqlx's `sqlite` feature and SQLCipher's `libsqlite3`
  conflict at link time.
- **No device to test.** Key loss, restore, interrupted migration, and low-memory iOS behaviours
  cannot be exercised here. A bug costs a user their meetings, which is the worst outcome for this
  product.
- Search, deletion by overwrite and secure erase get no easier: encrypted files make "crypto-erase"
  by key destruction possible only if there is one key per meeting, which multiplies the key management.

## Update: SQLCipher feasibility and the `encryption` feature

Evidence gathered by building it on a macOS host. Anything marked "not built" was not run.

**Linking works without a fork.** sqlx 0.8.6 links `libsqlite3-sys 0.30.1` with `bundled`. Adding that crate to
`skjald-core` with `bundled-sqlcipher-vendored-openssl` (cargo feature `encryption`, off by default) makes cargo
unify the features, so the one SQLite in the build becomes SQLCipher: no second sqlite, no `links = "sqlite3"`
clash. SQLCipher with no key set is plain SQLite, so plaintext databases still open and the Tauri crate,
`skjald-ffi` and the tests keep working against the same library. sqlx supports `key` as a connect pragma and runs
it first.

- Built and tested: `cargo test -p skjald-core --features encryption --lib database::encryption` (9 tests pass).
  The first build compiles OpenSSL from source (about 15 minutes with this repo's optimised dev profile; needs
  `perl` and `make`).
- ggml / whisper-rs: unrelated symbols (ggml has no sqlite and no OpenSSL). A test binary with `encryption,whisper`
  was linked on macOS (result in the commit message).
- Not built, still open: the iOS static library (`openssl-src` cross-compiles for `aarch64-apple-ios` and is widely
  used there, but `skjald-ios/scripts/build-core.sh` and the Xcode link have not run with it); Windows MSVC
  (vendored OpenSSL needs Strawberry Perl and NASM on the build machine); Linux; the Tauri crate with the feature
  (`frontend/src-tauri` has its own `DatabaseManager`); ONNX Runtime plus OpenSSL in one binary (`ort` links its own
  runtime and does not use OpenSSL, so no clash is expected, but it is unverified).
- Binary size grows by roughly 1.5 to 2 MB. Shipping strong crypto in an App Store build needs the export
  compliance question answered in App Store Connect (a release step, not code).

**What is implemented** (`skjald-core/src/database/encryption.rs`, behind the feature, wired into no host):
`DbKey` (256-bit raw key, zeroized, recovery code of 8 groups of 8 hex digits), a `KeyStore` trait for hosts,
`db_state` (plaintext header check), `open_encrypted` (a wrong key is `WrongKey` and writes nothing),
`migrate_plaintext`, `open_with_store`, `discard_backup`.

Migration order, chosen so no step can lose data: key generated, stored and read back **before** any file is
touched; WAL checkpointed (TRUNCATE); byte-for-byte backup `<db>.pre-encryption.bak` verified by SHA-256;
`sqlcipher_export` into `<db>.encrypting`; fsync; reopen with the key and compare `integrity_check`,
`user_version` and every table's row count; delete stale `-wal`/`-shm`; one atomic `rename` over the original.
A crash before the rename leaves the intact plaintext (the next run discards the half file and starts over); a
crash after leaves the verified encrypted file. The migration needs exclusive access: the host closes its pool
first. Peak disk use is about 3x the database size.

**Key loss.** An encrypted database whose key is gone returns `KeyMissing`; a replacement key is never created
(tested). Ways back, in order: the recovery code, then the plaintext backup if it has not been discarded yet. The
Keychain item is device-only by design, so a restore to another phone has the data but not the key. The backup
must be discarded only after the encrypted database has opened on a later launch **and** the person has seen (or
declined) the recovery code. Without either, the data is gone. That is a product decision still to be made.

**Audio and transcript files are not covered.** Only the SQLite file is. Recordings (`.m4a` via AVAssetWriter,
ffmpeg on desktop), checkpoints, `metadata.json`, the meeting markdown and the diagnostic trace stay in the clear,
and the transcript and outcome text are mirrored there too, so database encryption alone does not keep that text
off the disk. Audio needs a per-file container (AES-GCM frames) and decrypting readers for playback,
re-transcription, import and the cloud uploader; AVAssetWriter cannot write through a cipher, so there is a
plaintext window until a post-pass runs.

### Blockers before it can be switched on

1. Hosts must provide key storage: iOS/macOS Keychain (`AfterFirstUnlockThisDeviceOnly`; recording runs while
   locked), Windows Credential Manager/DPAPI, Linux Secret Service (headless Linux has none). Nothing in the tree
   reads a Keychain item today.
2. Tauri `DatabaseManager` and `skjald-ffi::open_core` must call `open_with_store`; the Tauri side also opens
   databases elsewhere (legacy import, WAL cleanup retry) which must not open an encrypted file unkeyed.
3. Product decision on key loss and backups, a recovery-code screen with wording, and whether the database stays
   in iCloud backups.
4. Device tests: interrupted migration on a real iPhone, low memory and disk, Keychain after restore/reinstall,
   background launch while locked.
5. CI builds of the feature on iOS, Windows and Linux (`perl`, `nasm`).
6. The mirror files and audio (above).
7. Only then touch the processing record: `appLevelEncryption` becomes `true` only when the open path went
   through `open_encrypted` and `db_state` reads `Encrypted`. It is untouched and stays `false` today.

### Rollout plan

1. Feature landed, default off. 2. CI builds with `--features encryption` for iOS/Windows/Linux. 3. A Keychain
`KeyStore` in `tauri-plugin-recording-session` (iOS/macOS) and a desktop one. 4. Route `open_core` and
`DatabaseManager` through `open_with_store` behind a runtime flag, default off, on a TestFlight build; exercise on
a device (`docs/DEVICE_TESTING.md` section 10). 5. Recovery-code UI, then mirrors and audio, then the
processing-record claim.

## Recommendation

1. Keep relying on the OS layer, and make the claim only when verified (done: this change).
2. Treat "no passcode" and "FileVault off" as the visible gaps and tell the person, which the record
   now does for the phone. A one-line warning on Mac for FileVault off is already covered by
   "The disk is not encrypted".
3. The database half now exists behind the off-by-default `encryption` feature (see the update above) but is not
   wired into any host. Do not enable it, or per-file encryption, until the blockers above are cleared.
   Original reasoning: The gain is real on a Mac without FileVault
   and for plaintext backups, but the cost is permanent data loss on key loss and a migration we
   cannot test on a device. Revisit if (a) a customer or regulator requires app-level encryption, or
   (b) there is a Cloud/sync design that needs per-meeting keys anyway [sync design pending: `docs/SYNC_DESIGN.md` section 8, `cloud/docs/contract-v4-sync.md`; note that design uses its own end-to-end keys for the synced copy and does not encrypt the local database]. If it is built [sync design pending]: one data key
   generated on first launch, wrapped in the Keychain (`AfterFirstUnlock`, not synced) *and* offered as
   a recovery code; per-meeting audio only; DB migration through a copy with a verified row count before
   the swap; behind a flag, off by default.
