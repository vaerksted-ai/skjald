# Sync design for skjald-core (PROPOSED)

**Status: the engine is built and dormant (skjald-core/src/sync, `Engine::enable` is the only thing that turns it on and
nothing in the app calls it). The sections below are the proposal; where the build differs, "As built" says how.**

**As built (core/sync-engine).** Differences from the text below, each decided while building:

- **Tombstones are not `deleted_at` rows.** A person's delete still hard-deletes the rows (nothing of the content stays on
  disk). The tombstone is the journal row (`op = 'delete'`, its clock) and, once the service has it, `sync_remote`. So no
  reader had to learn a new filter and `meetings.deleted_at` / `evicted_at` from the foundation migration are unused.
- **Eviction is `sync_meetings.state = 'evicted'`**, not a stub row, for the same reason. The sweep removes the rows as it
  always did and `sync::mark_evicted` records that it did; a pull never recreates such a meeting.
- **Every object is a document of fields with their own clocks** (`sync::doc`), so last-writer-wins is per field. The
  record's own clock (`hlc` on the service) is only the version of the whole object.
- **Reconcile pass.** Before each push the engine compares the local rows with what it last agreed with the service (hashes,
  `sync_base`) and journals anything no write path journaled. This is the backfill for the history window and the net under
  the write paths that are not edited (recording save, Watch import). Such rows are "reconciled", not "explicit", and never beat
  a delete (a delete beats an older edit, and for a change nobody timestamped the delete wins).
- **Tag ids** are assigned only once sync is on (`tags.id` stays NULL otherwise).
- **No key-check record**; a wrong key shows up as an authentication failure on the first record.
- The service accepts `/` in object ids and the kinds `typed`, `quotes`, `markers`, `gaps` (contract section 4 already used the
  slash; the first server version rejected it).

(When this was written as a proposal no code, no migration and no endpoint existed.) This is the client side of
`cloud/docs/contract-v4-sync.md`. Read that first. Questions for counsel: `docs/SYNC_LEGAL_BRIEF.md`.

Accepted decisions (T-28): end-to-end encrypted; titles, tags, outcomes, ticks, notes, transcript text with
corrections and speaker names as text sync; never audio, never voice prints; last writer wins per field with a hybrid
logical clock; ticks are an add-wins set with tombstones; a losing note is kept as an "other version"; a delete beats an
older edit and a newer edit restores; history is asked once (default new meetings plus 30 days); per-device retention
removes only the local copy and never tombstones; iPhone and iPad first.

**Size, candidly:** 6 to 10 weeks of one engineer, plus counsel. The risky part is not the network. It is that every
write path in `skjald-core` must now record what it changed, and every delete path must stop being a hard delete. A
missed path means silent divergence between devices. Section 12 sizes it by crate.

Table and function names below were checked against `skjald-core/migrations` and `skjald-core/src` at main a815d68.

## 1. Principles

1. The local SQLite database stays the source of truth on each device. The app works with no network and no account.
2. Sync is a layer: a **journal** of changes, a **sync engine** that moves them, and an **apply** step that merges remote
   records. Existing code paths do not know about the network.
3. Nothing is deleted from the server because a device was tidy. Only a person's delete is a tombstone.
4. The server cannot read anything. All merging is on devices.
5. No silent loss: when two edits collide and one loses, the loser is kept where the person can find it.
6. Off by default. `ENABLE_SKJALD_CLOUD` and a sync switch must both be on.

## 2. Schema additions (one migration, `skjald-core/migrations/<date>_add_sync.sql`)

No existing table is rewritten. New columns are nullable or defaulted.

| table | add | why |
|---|---|---|
| `meetings` | `deleted_at TEXT`, `origin_device_id TEXT`, `sync_state TEXT NOT NULL DEFAULT 'local'`, `evicted_at TEXT` | soft delete; where it was made; `local | pending | synced | conflict`; local-only removal marker (section 7) |
| `summary_processes` | `hlc TEXT` | clock of the outcome |
| `transcript_edits` | `hlc TEXT`, `deleted_at TEXT` | a correction can be reverted: that is a tombstone |
| `outcome_ticks` | `hlc TEXT`, `deleted_at TEXT` | untick is a tombstone, not a `DELETE` |
| `meeting_notes` | `hlc TEXT` | |
| `meeting_typed_notes` | `hlc TEXT`, `deleted_at TEXT` | |
| `tags` | `id TEXT` (new, stable), `hlc TEXT`, `deleted_at TEXT` | see section 3: `tags.name` is the PK today and a rename is not id-stable |
| `speakers` | `hlc TEXT` | name only (the voice print columns never sync) |

New tables:

- `sync_journal(id INTEGER PK AUTOINCREMENT, object_id, kind, hlc, deleted, created_at, pushed_at, attempts)`: one row per
  local change not yet acknowledged. Section 5.
- `sync_state(key PRIMARY KEY, value)`: `device_id`, `hlc_last`, `cursor`, `enabled_at`, `history_choice`, `key_id`,
  `account_id`, `snapshot_required`. (Or reuse `app_settings`, which is a key/value store; prefer a new table so
  "Delete everything" cannot wipe the clock by mistake. **Decide at build.**)
- `sync_remote(object_id PRIMARY KEY, kind, hlc, deleted, seq)`: the last record seen from the server for each object,
  used to tell "never synced" from "absent on the server" (section 7).

Every query that lists sessions must add `AND deleted_at IS NULL AND evicted_at IS NULL`. That is the second risk after
the delete paths: see the audit list in section 6. `timeline.rs`, `home.rs`, `ask.rs`, `outcome.rs` search and the
retention `rows()` are the readers to audit.

**Hard delete is still needed**, but only to purge a tombstone's content after it has been pushed and for erasure.
Soft-deleted meetings keep no content: on soft delete the content tables are emptied (section 6) so a "deleted" meeting
does not leave its text on disk.

## 3. Object kinds and what maps where

The server sees `kind` and `object_id` (contract section 4). Content is encrypted per record.

| kind | `object_id` | contents (encrypted) | source tables |
|---|---|---|---|
| `meeting` | `meeting-<uuid>` | title, `durationSeconds` (for the hour cap),  `created_at`, `started_at`, tag id, `platform`, `source`, `watch_id`, `origin_device_id`, `calendar_event_id`, `calendar_source`, `calendar_attendees`, `held_at`, language fields, `title` hlc | `meetings` |
| `outcome` | `<meetingId>/outcome` | the outcome markdown (`summary_processes.result` blob) and `status` | `summary_processes` |
| `notes` | `<meetingId>/notes` | `notes_markdown`, `notes_json`, plus an array of "other versions" | `meeting_notes` |
| `typed` | `<meetingId>/typed/<id>` | one typed note with its `t` | `meeting_typed_notes` |
| `ticks` | `<meetingId>/ticks` | add-wins set: `{itemKey: {addHlc, removeHlc|null, doneAt}}` | `outcome_ticks` |
| `lines` | `<meetingId>/lines/<n>` | chunks of original transcript lines (id, start, end, text, speaker display name, confidence), about 200 lines per chunk | `transcripts`, `speakers.display_name` |
| `edits` | `<meetingId>/edits/<lineId>` | correction text and the speaker name chosen | `transcript_edits` |
| `tag` | `tag-<uuid>` | name, created_at | `tags` |
| `quotes` | `<meetingId>/quote/<id>` | text snapshot, speaker name | `quotes` |
| `markers`/`gaps` | `<meetingId>/markers`, `/gaps` | arrays | `meeting_markers`, `meeting_gaps` |

Do **not** sync: audio files, `speaker_embeddings`, `speakers.voiceprint`, `webhook_deliveries`, `transcript_chunks`
(a derived copy of the transcript text: rebuilt on the device that needs it), `meeting_consent` (see OPEN C1),
settings, calendar tokens, `dictations`, `dictionary`, `cloud_jobs`, `erasure_receipts`, `meeting_erasures`, API keys.

**OPEN C1: should `meeting_consent` sync?** It is the record that the person announced the recording, in the wording
shown. It is evidence, and it is about other people. Recommended: yes, as part of the `meeting` object, so the record
survives losing the phone. Counsel to confirm (brief, item 4). Until decided, do not sync it.

### 3.1 Mapping problems found in the existing schema

- **Tags.** `tags.name` is the PK, `meetings.tag` references it with `ON UPDATE CASCADE` (migration
  20260929000000), and `TagsRepository::rename` is an `UPDATE tags SET name` (`repositories/tag.rs:55`). A rename on one
  device and a tag use on another would collide by name. Add a stable `tags.id`; sync the tag as an object; keep
  `meetings.tag` as the name locally for now and carry `tagId` in the `meeting` object. Apply maps id to local name.
  Two devices that independently create "Sales" produce two ids; apply merges by case-insensitive name (the unique
  constraint) and keeps the lowest id. **OPEN S1: confirm this merge rule.**
- **Ticks.** `outcome_ticks` is keyed by `item_key`, a hash of the item's normalised text
  (`sessions/ticks.rs:item_key`, 16 hex chars). Rewriting the outcome changes text and therefore keys; that is
  existing behaviour and also true across devices. Unticking is `DELETE FROM outcome_ticks` (`ticks.rs:57`, `:91`):
  must become a tombstone (`removeHlc`). The ticks object holds the whole set so add-wins is decided on the device:
  a tick is live if `addHlc > removeHlc`.
- **Speakers.** `speakers` rows are global and per device (`speaker-me`, voice print columns). A line references a
  local `speaker_id`. Sync the **display name as text** inside `lines` and `edits`. On apply, the receiving device
  finds or creates a local speaker with that name, via `SpeakersRepository::find_or_create_speaker_and_reassign`
  (`repositories/speaker.rs:150`) and gives it **no voice print**. Naming a speaker on one device therefore does not
  teach another device the voice. This is a known cost of "never voice prints": say it in the UI. `speaker-me` maps to
  "Me" and must stay a per-device identity: sync as the literal name "Me" and map it to the receiving person's own
  `speaker-me`. **OPEN S2:** if a meeting was recorded by someone else's account, "Me" is wrong; not applicable until
  sharing exists.
- **Corrections.** `transcript_edits` has `text`/`speaker_id` each NULL when unchanged, keyed `(meeting_id, line_id)`.
  Per-line object, last writer wins on the whole edit. **OPEN S3:** per-field (text vs speaker) is more precise but
  doubles records; recommended whole-edit.
- **Re-transcription.** `whisper/rest.rs:212` `replace_lines` deletes every `transcripts` row and re-inserts with **new
  line ids** (when "Transcribe the rest"/full re-run). Corrections point at line ids, so a re-transcribe orphans edits on
  every device. Rule: a `lines` generation counter in the `meeting` object; a re-transcribe bumps it, tombstones the
  old `lines` chunks and `edits`, and writes new chunks. Other devices drop edits of the older generation.
  This must be built before `lines` syncs.
- **Outcome blob.** `summary_processes.result` is JSON text with markdown, plus `result_backup`/`result_backup_timestamp`.
  Sync only the current `result`. The backup is local undo.
- **Notes.** `meeting_notes` is read by `sharing/outcome.rs:239` and deleted by `erasure.rs:803`, but **no writer was
  found in `skjald-core` or `skjald-ffi`** at this commit (grep for INSERT/UPDATE finds only tests). The notes write
  path must be located (probably the Swift side through a different command) before the journal can hook it. Verify first.
- **Title.** `save_meeting_title` (`sessions/actions.rs:283`), `outcome.rs:155` (the outcome writer sets a title) and
  `repositories/meeting.rs:346,370` all `UPDATE meetings SET title`. Three writers, one field.
- **Ids.** `meetings.id` is `meeting-<uuid v4>` (`recording/save.rs`), safe across devices. Lines are
  `transcript-<uuid>`. Imports and the Watch use the same id scheme through `importing.rs:753`.

## 4. Hybrid logical clock

- `Hlc { wall_ms: u64, counter: u16, node: [u8;4] }`, serialized `0001760000000-00001-ab12cd34` (fixed width, sorts as a
  string). Lives in `skjald-core/src/sync/hlc.rs`.
- `tick()` on every local write; `observe(remote)` on every apply. State persisted in `sync_state.hlc_last` in the same
  transaction as the write it stamps, so a crash cannot reuse a value.
- The device never trusts a remote value more than 24 h ahead of its own clock when observing (matches the server's
  `clock_ahead`); it clamps and logs instead. **OPEN H1** (contract).
- Wall time moves backwards (user changes the clock, DST is not an issue as it is UTC): `max(last, now)` keeps order.
- Tests: property tests for monotonic order, merge commutativity and idempotence.

## 5. Change journal

Every mutation that reaches a synced object appends to `sync_journal` **in the same SQLite transaction** as the data
change. A single function does it: `sync::journal::record(tx, object_id, kind, deleted)`. It stamps the hlc, sets the
object's `hlc` column and appends a row. If sync is off (`sync_state.enabled_at` is NULL), `record` does nothing and
costs nothing; turning sync on runs the backfill (section 9) instead of relying on the journal.

Why in the transaction: a journal written after the fact loses changes on a crash. **OPEN J1: SQL triggers or
explicit `record` calls?** Triggers cannot be forgotten at a new call site, which is the main risk. The catch is the
HLC: a trigger cannot call Rust unless a SQLite function is registered on the connection (possible with sqlx, needs a
spike). Fallback: the trigger appends a journal row with a NULL hlc and the engine stamps it, in journal order, before
the first push; order within one device is preserved because the journal is ordered by id. Recommended: triggers, after
the spike.

Coalescing: the engine pushes the latest state of an object, not every intermediate edit. A journal row means "this
object changed"; the engine reads the current rows, builds the record, encrypts, pushes, and on `accepted` or
`duplicate` deletes journal rows with `id <= max id it read for that object`.

## 6. Delete paths: every one must change

Today all deletes are hard deletes across a list of tables. With sync on, a person's delete becomes a soft delete plus a
tombstone push, and purges content locally. A **local-only** removal becomes an eviction. These are the exact places.

| path | where | today | with sync on |
|---|---|---|---|
| Delete a session (person) | `sessions/actions.rs::delete_meeting` (`:329`) -> `MeetingsRepository::delete_meeting` (`repositories/meeting.rs:~405-445`) | deletes `transcript_chunks`, `outcome_ticks`, `summary_processes`, `transcripts`, `webhook_deliveries`, then `meetings`; then removes the folder | set `meetings.deleted_at`; delete content rows (as today, except `meetings`); tombstone the object ids (meeting, outcome, notes, ticks, lines, edits, typed, quotes, markers, gaps); remove the folder (audio is local-only); keep the `meetings` row as a tombstone (id, `deleted_at`, `hlc` only) until the tombstone is acknowledged and 90 days old, then hard delete |
| Retention sweep, text | `settings/retention.rs::sweep` (`:188`) -> `delete_meeting_rows` (`:~425-445`) | after the text limit, deletes the session | **eviction, not delete**: remove content and folder, set `evicted_at`, journal nothing, keep a `sync_remote` row so pull does not bring it back. See section 7 |
| Retention sweep, audio | `retention.rs::delete_audio` | deletes the audio file | unchanged (audio is never synced) |
| Legal hold | `retention.rs::set_hold` (`:370`) sets `meetings.held_at` | skips held meetings in sweep, wipe | hold stays local to the device; a remote tombstone for a held meeting is not applied. **OPEN LH1** below |
| Erasure of a person | `settings/privacy/erasure.rs::run_erasure` (`:869`), per session at `:~715-760`; `delete_session_rows` (`:790`) | `RemoveLines` deletes `transcript_edits`, `quotes`, `transcripts` rows, blanks `summary_processes.result` and `transcript_chunks`; whole-session delete uses `delete_session_rows` | must journal tombstones for removed `lines` chunks (re-written without the lines), `edits`, `quotes`, and an outcome record that is blank. Replace mentions rewrites the same objects. **Erasure must also reach the server copy**: after the local pass, the engine pushes before the receipt says "done on this device", and the receipt records whether the synced copy was reached. Offline: the receipt says so and the erasure stays queued |
| Delete everything | `settings/privacy/wipe.rs::wipe` (`:58`) uses `delete_session_rows` per non-held session | local only | asks one more question first: "also delete the synced copy?" Default yes when sync is on. Yes -> tombstones for all and `DELETE /v1/sync/data`. No -> evict locally and turn sync off for this device (otherwise the next pull restores everything) |
| Forget voice prints | `settings/voices.rs::forget_all_voice_prints` | deletes embeddings | unchanged: not synced |
| Remove a tag | `repositories/tag.rs::delete` (`:74`) | `DELETE FROM tags`, FK sets meetings' tag NULL | soft delete the tag, tombstone it, journal each affected meeting (their tag changed) |
| Untick | `sessions/ticks.rs::set_tick` (`:~50-60`) and `:91` | `DELETE FROM outcome_ticks` | set `deleted_at`/remove hlc; journal the `ticks` object |
| Revert a correction | `repositories/transcript_edit.rs` (`:66`) | `DELETE FROM transcript_edits` | tombstone |
| Quote removed | `repositories/quote.rs:75` | `DELETE FROM quotes` | tombstone |
| Re-transcribe | `whisper/rest.rs::replace_lines` (`:~208`) | deletes `transcripts` rows | generation bump, section 3.1 |
| Speaker removed | `repositories/speaker.rs:~281-285`, `erasure.rs::delete_voice_prints` (`:~820`) | deletes voice and prints | voice prints: unchanged. Speaker rows: not synced as rows. Names on lines already in `lines`/`edits` |
| Cloud account deleted | `cloud/account.rs::delete_account` (`:480`) | clears the session | the service erases synced data; the device must stop sync, **keep local data**, clear `sync_state` and `sync_remote`, and keep keys until the person says otherwise (section 8) |
| Fail-safe cleanups | `lifecycle.rs` (recovered/abandoned sessions), `importing/inbox.rs::sweep` | | audit for deletes of `meetings` rows; none expected to affect synced data, but verify |

The audit rule: `grep -rn "DELETE FROM \(meetings\|transcripts\|summary_processes\|outcome_ticks\|transcript_edits\|meeting_notes\|meeting_typed_notes\|quotes\|tags\)"`
in `skjald-core` and `skjald-ffi` must return only the paths in this table plus tests. Add a **test that fails if a new
`DELETE FROM meetings` appears** outside an allow-list (a source scan, cheap and effective).

**OPEN LH1: legal hold and sync.** A hold means "never auto-delete; survives a wipe". Three readings: (a) hold is local
and a remote delete is applied anyway; (b) hold syncs and a held meeting refuses remote deletes on every device; (c) hold
is local and a remote tombstone for a held meeting is **not applied** and the meeting is flagged "deleted elsewhere, kept by hold". Recommended **(c)**, because a hold is
evidence-preservation and must never be defeated by another device. Counsel should confirm (brief item 6). The server
still ends up with a tombstone; the held device keeps its copy and stops syncing that meeting.

## 7. Per-device retention and eviction

Decision 5: retention removes only the local copy and never tombstones. So a swept meeting must not come back at the
next pull.

- Sweep sets `evicted_at` and clears content. The `meetings` row stays as a stub (id, title blank, `evicted_at`) with
  its `sync_remote` row.
- Pull: when a remote record exists for an object whose local stub has `evicted_at`, **skip it** - unless the remote
  record's hlc is greater than what the stub saw **and** it is a content change (someone edited it elsewhere). Then
  either restore or keep evicted. **OPEN V1.** Recommended: stay evicted; the person chose to keep this device lean.
  Show nothing. A manual "Download again" per meeting can restore the stub.
- If the person's retention is stricter on one device (7 days on an iPhone, keep on the Mac), the phone's copy
  disappears while the Mac keeps it. That is intended, and the explainer must say it.
- A meeting evicted here and **deleted** elsewhere: apply the tombstone, then hard delete the stub.
- Audio retention is unaffected.

## 8. Key management

Goal: the server cannot read content; a person can lose a phone and keep their data; no support person can recover a
key.

- **Account data key (ADK):** 32 random bytes generated on the first device that enables sync. Never leaves
  the device unwrapped.
- **Per-meeting subkey:** `HKDF-SHA256(ADK, info = "skjald/meeting/" + meetingId)` -> 32 bytes. Records of a
  meeting are encrypted with that subkey. `meeting` objects themselves and `tag` objects use the ADK-derived
  `"skjald/account"` key. A record is `version | keyId | nonce | AEAD`; AEAD is **XChaCha20-Poly1305** (long random
  nonce, no counter state) with the `object_id`, `kind` and `hlc` as associated data, so a record cannot be moved to
  another object. **OPEN K2:** AES-GCM-256 is the alternative (hardware on Apple, available in CryptoKit); XChaCha is
  chosen to avoid nonce-reuse risk with random 96-bit nonces at scale. Recommended XChaCha20-Poly1305 via the Rust
  `chacha20poly1305` crate, the same code on every platform. Needs a crypto review before launch, not just tests.
- **Per-meeting subkeys enable one thing:** deleting a meeting's subkey on devices does not help (it is derived), so
  this is **not** crypto-erase. It limits what one leaked subkey reveals. State that honestly. Its value is small;
  **OPEN K3: skip subkeys in v1?** A single ADK is simpler and loses little. The owner's decision lists subkeys, so they
  are specified here, but recommend keeping them only if Mac/Windows key sharing needs per-meeting rotation. Decide before build.
- **Wrap in iCloud Keychain:** the ADK is stored as a Keychain item with `kSecAttrSynchronizable = true`,
  `kSecAttrAccessibleAfterFirstUnlock`, via a Swift plugin (like `tauri-plugin-storekit`). Apple devices on one Apple ID
  get it. Not verifiable here: Personal Team and a real iCloud account needed.
- **Recovery code:** 128-bit random, shown once at enabling as 8 groups of 4 base32 characters, with "write this down
  or save it in your password manager". `wrapKey = Argon2id(code, salt)`; `wrapped = AEAD(wrapKey, ADK)`; the wrapped
  blob goes to the server (contract section 13, OPEN K1: **the owner decided to keep it**; pending counsel, brief item 32;
  exactly what that means and the removal path are in SYNC_CRYPTO.md section 5) and, optionally, also exportable as a file.
- **New device (same Apple ID):** gets the ADK from iCloud Keychain, verifies it by decrypting a **key check record**
  (`kind: meeting`, a fixed object `account/keycheck`).
- **New device (no iCloud Keychain, e.g. Windows):** asks for the recovery code, fetches the wrapped blob, unwraps.
- **Rotation:** a new ADK gets a new `keyId`; devices keep old keys to read old records; the engine re-encrypts and
  re-pushes everything under the new key in the background (cost: all data re-uploaded once), then the old key is
  retired after every active device has confirmed (`devices.last_pull_cursor_seen` is not enough: needs a per-device
  `key_ack`). **OPEN K4:** rotate only on demand ("I lost a device", "I think my code leaked"), never on a schedule.
  Recommended yes.
- **Key loss:** all devices lost, Keychain gone, no code = the synced data is unrecoverable. The server cannot help.
  The person can start sync again from a device that still has local data, or from nothing. The UI must say this on
  the explainer and before the code is dismissed ("I've saved it" requires typing the first group back). Local data on
  any surviving device is unaffected.
- **Wrong or changed key on a device** (keyId unknown): records are kept, shown as "needs the key", never dropped.
- **Mac/Windows later:** same code; key delivery by recovery code on Windows/Linux (no iCloud Keychain); on Mac by
  Keychain. The Tauri crate already depends on skjald-core (`frontend/src-tauri/Cargo.toml`), per the memo.
- **Backups:** the ADK in iCloud Keychain syncs but is not in an unencrypted device backup; an iTunes backup restore
  to a new phone brings the local database but not the key. The database restore must therefore find sync "on but locked"
  and prompt for the recovery code. Test needed.

## 9. First enable

1. Settings > Cloud > sync switch. Explainer: what syncs, what does not (audio, voice prints), that it is encrypted
   so Skjald cannot read it or help if the code is lost, what the other people in recordings means (links to the
   consent wording once counsel signs off).
2. Require an account and an active Cloud plan (Personal or Business; all plans sync, there is no trial). Hosting is in the EU (contract-v4 decision 7). Show the storage allowance ("86 of 200 hours stored") next to the processing allowance, and in the history question show how many hours the choice adds. Register the device (`POST /v1/devices`).
3. Generate ADK, store in Keychain, show recovery code, confirm.
4. **History: only meetings recorded after sync was turned on** (counsel's stricter default, replacing the question below).
   The enable time is stored and the reconcile pass, the backfill and the push all refuse a meeting created before it,
   whatever journaled it (a rename of an old meeting included); `last 30 days` and `everything` exist in the core but are
   refused (`history_disabled`) unless the second, off-by-default flag is on (`Engine::set_history_options`,
   `sync_set_history_options`, Swift `SettingsFlags.syncHistory`). The text of the original proposal follows.
   Original: "Sync past meetings?" Options: New meetings only / New plus last 30 days (default) /
   Everything. Show count and size estimate ("84 meetings, about 12 MB"). The choice is stored
   (`sync_state.history_choice`) and can be extended later from Settings, never silently.
5. Backfill: stop adding meetings when the plan's hour cap (contract-v4 section 7.1) would be exceeded; the rest stay `local`, with the count of hours over. For each chosen meeting, journal all its objects in dependency order (`meeting`, `lines`, `edits`, `outcome`,
   `ticks`, `notes`, `typed`, `quotes`, `markers`, `gaps`); push in batches of 50; resumable; shows progress and is paused
   on cellular if the setting says so (**OPEN N1**: Wi-Fi only default?).
6. Pull everything the server has, merge.
7. Sync state per session: `local` (not chosen), `pending`, `synced`, `conflict`. `SYNCED` tag in UI follows `synced`.

**Sessions older than the choice** stay `local` forever unless the person extends the window. Say so in the row.

Dedupe on a second device: ids are global, so two devices that both held the same meeting (a Watch recording imported
twice is blocked by `meetings.watch_id` unique index, `importing.rs:753`) merge by id. An import of the same file twice on
two devices creates two ids and two meetings; that is not a sync bug, but will look like one.

## 10. Turning off, signing out, plan lapse

- **Turn off, keep synced copy:** stop the engine, clear the journal, keep local data, keep `sync_remote`
  (so turning it back on does not re-download everything), keep the key. The server copy stays.
- **Turn off, delete my synced copy:** call `DELETE /v1/sync/data`, then as above and clear `sync_remote`. Local data
  untouched. State clearly that **other devices lose sync** (they receive `410 sync_erased`, switch sync off and keep
  their local copy).
- **Sign out:** stop the engine, keep local data and keys, show "sync is paused, sign in to continue". Never delete
  anything locally or remotely. The device row is revoked by logout.
- **Plan lapse:** the first `402 sync_frozen` pauses the engine; no local removal; "paused" line (T-28). Reading the
  server stays allowed, so pull continues until `frozenUntil`.
- **Account deleted elsewhere:** `401` then `410`: same as sign out, plus `sync_state` cleared.
- **Key unavailable:** engine does not start; row says "needs your recovery code".

## 11. Watch recordings

The Watch records and queues; the phone imports (`watch_capture.rs`, `importing.rs`, `meetings.watch_id`). Sync
starts **after the phone import** creates the meeting, with `origin_device_id` = the phone and `source = 'watch'`.
The Watch itself is not a sync client. A second iPhone on the same account receives the finished meeting through sync,
not from the Watch. The phone's outcome (`outcome-written`) triggers the journal like any outcome. No change to the
Watch app. Risk: if the phone is lost before the Watch acknowledgement, the Watch still holds the file; sync is irrelevant
there.

## 12. Build plan and sizes

Phased; each phase ships behind `ENABLE_SKJALD_CLOUD` and a sync flag, is mergeable alone, and leaves sync off.

| phase | scope | crate | size |
|---|---|---|---|
| 0 | Approve contract v4 and the legal brief. Spike: triggers vs explicit journal (OPEN J1), notes write path, crypto choice review | - | 3 to 5 days, owner and counsel time not counted |
| 1 | Service: `devices`, `sync_objects`, push/pull, status, quotas, freeze, deletion, tests; `ENABLE_SYNC` | `cloud` (TS) | 1.5 to 2 weeks |
| 2 | Core foundations: migration, HLC, soft deletes, **every delete path in section 6**, source-scan test, readers filter `deleted_at`/`evicted_at`, tags id | `skjald-core` | 1.5 to 2 weeks (the risky one) |
| 3 | Journal, crypto, sync engine (push, pull, apply, conflicts, tick set, notes other-version, eviction), keyring client, backfill | `skjald-core` | 1.5 to 2 weeks |
| 4 | Phase-1 data on the wire: `meeting`, `outcome`, `ticks`, `tag`; Phase-2: `notes`, `typed`, `lines`, `edits`, `quotes`; re-transcribe generation | `skjald-core` | included in 3, split by release |
| 5 | Commands, status, events, error mapping | `skjald-ffi` | 2 to 3 days |
| 6 | iOS UI: switch, explainer, "What syncs", history question, recovery code, FROM tag, SYNCED state, quiet error, turn-off sheet; Keychain plugin; silent push, background fetch | `skjald-ios` (Swift) | 1 to 1.5 weeks |
| 7 | iPad parity (shares most of 6) | `skjald-ios` | 2 to 3 days |
| 8 | History backfill UI, Mac client, Windows later | Tauri crate, desk shell | 1 week for Mac; Windows later; only if Mac is still meant as a sync client (open product question, see memo) |
| - | Legal review of consent wording, policy, label | counsel | before any TestFlight |

Total: 6 to 10 weeks of one engineer for phases 1 to 7. Phase 2 is where schedules slip: it touches code that works.

Release order: Phase 1 data (meeting, outcome, ticks, tag) first, text only; then notes and transcript; then history.

## 13. Test plan

**Automated, in this environment:**

- HLC: property tests (monotonic, merge commutative/associative/idempotent, clock-skew clamp).
- Merge: given two histories of edits, any delivery order converges to the same state. Fuzz with random op sequences on
  N simulated devices over an in-memory fake server; compare final states. This is the most valuable test.
- Per field: LWW title/tag/outcome; ticks add-wins with tombstones (tick, untick, tick on different devices); notes
  other-version created on concurrent edit and never lost; delete vs older edit vs newer edit (restore).
- Delete-path tests: for each row in section 6, with sync on: tombstone written, content gone, folder gone,
  nothing returns on the next pull; eviction does not tombstone and does not come back; erasure reaches the server copy
  or the receipt says it did not; held meetings survive remote tombstones (LH1).
- Source-scan test for new `DELETE FROM meetings`.
- Migration test on a copy of a database with real-shaped data; `deleted_at` filters in every reader.
- Crypto: round-trip, tamper (changed `object_id` AAD fails), wrong key, version byte, recovery-code wrap/unwrap, key
  rotation re-encrypt.
- Cloud service: contract tests for each status in the push response, idempotence by `(object_id, hlc)`, compaction
  and `snapshot_required`, freeze and export, deletion, quotas, rate limits. A real Postgres, as the existing tests do.
- Backfill: resumable after a kill at a random point; no duplicate objects.
- Hour cap: at the cap new meetings stay `local`, nothing is deleted, hours-over is right to the minute, edits to synced meetings still sync, dropping under the cap resumes oldest first.
- Size measurement: record real ciphertext bytes per hour for a set of real meetings (Danish, English, long, short) and replace the computed table in contract section 7.3.

**Cannot be verified without real devices (be honest in the release notes):**

- iCloud Keychain sync between two Apple devices; Keychain item survival across restore; behaviour with Advanced Data
  Protection on and off.
- Silent push delivery timing and throttling by iOS; background fetch while backgrounded or in Low Power Mode.
- Two phones editing offline, then reconnecting, for hours; real clock skew.
- StoreKit lapse and restore driving `sync_frozen` (needs the paid team, Sandbox, `docs/DEVICE_TESTING.md`).
- The Watch path end to end into a second device.
- Memory and battery cost of backfill on an iPhone SE (the app's smallest target).
- Key-loss recovery UX with real people.

Add a sync section to `docs/DEVICE_TESTING.md` when the first phase is built.

## 14. Risks, plainly

1. A write path that does not journal causes silent divergence. Mitigation: triggers, source-scan test, fuzz test.
2. Soft deletes leak into queries; deleted content shows in search or Ask. Mitigation: one `live_meetings` view used
   by readers; audit list.
3. E2EE makes support impossible for key loss. Mitigation: honest UI, recovery code, wrapped key (OPEN K1).
4. Erasure and "delete everything" have a promise ("it is gone") that now has two copies. Mitigation: section 6.
5. Re-transcribe orphaning corrections: fix before `lines` syncs.
6. Crypto written by us, even with a good library. Mitigation: external review before launch; no custom primitives.
7. Voice print asymmetry: names sync, voices do not. A second device will not recognise a voice the first one named.
   Product must accept and word it.
8. Metadata the server sees (contract section 12).
9. Schedule: the estimate is 6 to 10 weeks; with legal back-and-forth, calendar time is longer.

## 15. OPEN list (summary)

| id | question | recommended |
|---|---|---|
| C1 | sync `meeting_consent`? | yes, with counsel's OK |
| S1 | tag merge by name, lowest id wins | yes |
| S2 | "Me" mapping | map to the receiving account's own |
| S3 | corrections per whole edit | yes |
| J1 | triggers or explicit journal | triggers, spike first |
| LH1 | legal hold vs remote delete | (c) not applied, flagged |
| V1 | evicted stub vs remote edits | stay evicted |
| K2 | cipher | XChaCha20-Poly1305 |
| K3 | per-meeting subkeys in v1 | skip unless needed |
| K4 | rotation | on demand only |
| N1 | backfill on cellular | Wi-Fi only default |
| Q-hours | **hours cap counted on the device** from `durationSeconds`; at the cap new meetings pause, nothing is deleted, the app says hours over (contract section 7) | decided in form |
| H1, T1, T2, Q1 to Q5, L1, E1, M1, M2, K1, R2 | see contract section 16 (P1 and R1 resolved: all plans sync, EU hosting) | |
