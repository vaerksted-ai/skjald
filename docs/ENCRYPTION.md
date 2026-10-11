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

## Recommendation

1. Keep relying on the OS layer, and make the claim only when verified (done: this change).
2. Treat "no passcode" and "FileVault off" as the visible gaps and tell the person, which the record
   now does for the phone. A one-line warning on Mac for FileVault off is already covered by
   "The disk is not encrypted".
3. Do not implement SQLCipher or per-file encryption now. The gain is real on a Mac without FileVault
   and for plaintext backups, but the cost is permanent data loss on key loss and a migration we
   cannot test on a device. Revisit if (a) a customer or regulator requires app-level encryption, or
   (b) there is a Cloud/sync design that needs per-meeting keys anyway [sync design pending: `docs/SYNC_DESIGN.md` section 8, `cloud/docs/contract-v4-sync.md`; note that design uses its own end-to-end keys for the synced copy and does not encrypt the local database]. If it is built [sync design pending]: one data key
   generated on first launch, wrapped in the Keychain (`AfterFirstUnlock`, not synced) *and* offered as
   a recovery code; per-meeting audio only; DB migration through a copy with a verified row count before
   the swap; behind a flag, off by default.
