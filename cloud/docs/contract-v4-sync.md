# Skjald Cloud contract v4 (sync of meetings across devices) - PROPOSED

**Status: proposal. Nothing in this file is built.** It adds to contract-v3.md and changes none of it. It is
written so the owner and counsel can approve or change it before any code is written (TASKS T-28 asks for that
order). Anything marked **OPEN** is not decided; the recommended answer is given next to it. Client design is in
`docs/SYNC_DESIGN.md`; the questions for counsel are in `docs/SYNC_LEGAL_BRIEF.md`.

Decisions the owner has accepted (T-28), which this contract implements:

1. End-to-end encrypted. The server stores ciphertext only.
2. Synced: titles, tags, outcomes, to-do ticks, notes, transcript text with corrections, speaker names as text.
   Never audio. Never voice prints.
3. Retention: kept while sync is on and the plan is active. A lapsed plan freezes the data for 90 days, then export
   is offered. Account deletion erases all. Turning sync off offers "delete my synced copy".
4. Conflicts: last writer wins per field with a hybrid logical clock (HLC). Ticks are an add-wins set with
   tombstones. A losing note text is kept as an "other version". A delete beats an older edit; a newer edit
   restores.
5. History: asked once on enabling; default is new meetings plus the last 30 days. Per-device retention removes only
   the local copy and never writes a tombstone.
6. Clients: iPhone and iPad first. Mac and Windows later.
7. Hosting is in the EU (owner, resolves R1). All sync storage, backups and the database run in the EU. The host and
   region name are TODO(owner) and must be written into the policy.
8. All Cloud plans sync (Personal and Business); there is no trial. Quotas are in hours (section 7).

Facts about the current service this proposal builds on (verified at main a815d68):

- Sessions already carry a `device_name` (`cloud/src/migrations/accounts.ts`, contract-v3 lines 15 and 17).
- `PUT/DELETE /v1/devices/push` registers push tokens only (`cloud/src/routes/devices.ts`). There is no device list.
- Job content is purged 24 h after done (`RESULT_TTL_HOURS`, `cloud/src/retention.ts`). Sync cannot reuse the `jobs` table.
- A subscription belongs to the account (contract-v3 lines 9 and 56), so entitlement already works on every device.
- Rate limiting is a sliding window over `rate_events` (`cloud/src/ratelimit.ts`).

## 1. Model in one paragraph

The server holds, per account, a set of **objects**. An object is one opaque encrypted record with a kind, a clock
value and a deleted flag. The server never parses `ciphertext`. Devices push changes, pull changes after a cursor,
and merge locally. All conflict handling happens on the devices, using the clock the device put on each record. The
server only orders records, rejects bad ones, enforces limits and keeps tombstones.

## 2. Auth

Unchanged: `Authorization: Bearer <session token>` (contract-v3). Sync routes are **account sessions only**. A static
`API_KEYS` token gets `403 {code: "account_required"}`. Every request carries `X-Skjald-Client` and, for sync routes,
`X-Skjald-Device: <deviceId>` (a device registered below). A sync request without a registered device id is
`400 {code: "device_required"}`. A device id that belongs to another account, or has been revoked, is
`403 {code: "device_revoked"}`; the client then stops syncing and tells the person (it does not delete local data).

Sync routes also require an active plan with sync (`tier.sync = true`): see section 9. Without it:
`402 {code: "no_plan"}`, except the read-only routes that stay open while frozen (section 9).

## 3. Devices

A `devices` table. A device is created at sign-in or when sync is first enabled.

| column | |
|---|---|
| `id` | uuid, chosen by the server |
| `account_id` | owner |
| `name` | text, from the app (`deviceName`), editable by the person. Visible to the server. |
| `platform` | `ios \| ipados \| macos \| windows` |
| `app_version` | last seen |
| `created_at`, `last_seen_at` | timestamps |
| `session_id` | the session the device is bound to; sign-out revokes the device |
| `revoked_at` | null while active |
| `sync_enabled_at` | null until this device turned sync on |
| `last_pull_cursor_seen` | highest cursor this device acknowledged (used for compaction, section 7) |

| | |
|---|---|
| `POST /v1/devices` | `{name, platform, appVersion}` -> `201 {device}`. Idempotent per session: a second call returns the same device. |
| `GET /v1/devices` | `{devices: [{id, name, platform, lastSeenAt, current, syncEnabledAt}]}`. Source for "on {n} devices" and "last synced". |
| `PATCH /v1/devices/{id}` | `{name}` -> `{device}`. |
| `DELETE /v1/devices/{id}` | `204`. Revokes the device and its session. Does not delete synced objects. A device may revoke any other device of the same account. |

The existing `PUT/DELETE /v1/devices/push` stays. A push token is linked to the device row (`push_tokens.device_id`,
nullable for old rows).

**OPEN D1: is the device name acceptable to store in clear?** It is a label like "Sebastian's iPhone" and can contain a
person's name. Recommended: yes, show it in the privacy copy, and let the person rename it. It could be encrypted with
the data key, but then a new device could not be named in the list until it has the key. Keep in clear for v1.

## 4. Objects

A record is `(account_id, object_id, kind, hlc, deleted, ciphertext, size)` plus server fields.

| field | type | notes |
|---|---|---|
| `account_id` | uuid | from the session; never from the body |
| `object_id` | text, 1 to 128 chars `[A-Za-z0-9_.:/-]` (the slash was added with the engine: the ids below contain one) | chosen by the client. For a meeting: its id (`meeting-<uuid>`). For a field object: `<meetingId>/<kind>[/<subkey>]`. The server treats it as opaque and it **is visible to the server**. |
| `kind` | enum | `meeting`, `outcome`, `notes`, `ticks`, `tag`, `lines`, `edits`, `speakers`, `typed`, `quotes`, `markers`, `gaps` (list in `docs/SYNC_DESIGN.md` section 3; the last four were added with the engine). Visible to the server. |
| `hlc` | text, fixed width | `<wallMs 13 digits>-<counter 5 digits>-<deviceId first 8 hex>`. Compares as a string. See section 4.1. |
| `deleted` | boolean | tombstone when true; `ciphertext` is then empty |
| `ciphertext` | bytes | `version(1) \| keyId(4) \| nonce(24) \| AEAD ciphertext+tag` (24, not 12: XChaCha20-Poly1305, docs/SYNC_CRYPTO.md section 3). Opaque to the server beyond a version byte check. |
| `size` | int | `ciphertext` length in bytes |
| `seq` | bigint, server | monotonic per account, assigned on accept; this is the pull cursor |
| `origin_device_id` | uuid, server | from `X-Skjald-Device`; used for "FROM MAC" in the UI. See the privacy note in section 12. |
| `received_at` | timestamp, server | |

Primary key `(account_id, object_id)`. Latest accepted version wins on the server; older versions are not kept.

### 4.1 Hybrid logical clock

The device holds `(wallMs, counter)`. On a local write: `wall = max(now, last.wall)`; the counter increments if the wall
did not advance. On receiving a record: advance to `max(local, remote)` as usual for an HLC. The serialized form
sorts as a string. Ties on the full string cannot happen because the device suffix differs.

The server **rejects** a record whose `wallMs` is more than 24 h ahead of the server clock (`422 {code: "clock_ahead"}`)
and does not trust wall time otherwise. A device with a wrong clock therefore cannot pin a field forever.
**OPEN H1: the allowed skew.** Recommended 24 h ahead, no limit behind (an offline device writes old times honestly).

### 4.2 Accept rule

For each pushed record the server compares `hlc` with the stored record for `(account_id, object_id)`:

- no stored record: accept, assign `seq`;
- stored `hlc` equal: it is a retry. Accept as a no-op and return the existing `seq` (idempotent by `(object_id, hlc)`);
- stored `hlc` lower: accept, replace, assign a new `seq`;
- stored `hlc` higher: do **not** replace. Answer `superseded` with the stored record's `hlc` and `seq`, and the device
  pulls it.

The server does not look inside records, so "delete beats older edit, newer edit restores" falls out of the compare:
a tombstone is a record with `deleted = true` and its own `hlc`. A later edit has a higher `hlc` and replaces the
tombstone. The device decides whether to show that as a restore (SYNC_DESIGN section 6).

Per-field merge and the add-wins tick set happen on the device, inside objects: see SYNC_DESIGN. For `ticks`, notes
"other versions" and similar, the object content carries its own per-element clocks, and the server still sees one
record.

## 5. Sync endpoints

### 5.1 Pull

`GET /v1/sync/changes?since=<cursor>&limit=<n>` ->

```json
{ "changes": [ { "objectId": "...", "kind": "outcome", "hlc": "...", "deleted": false,
                 "ciphertext": "<base64>", "size": 1234, "seq": 4711, "originDeviceId": "..." } ],
  "cursor": "4711", "hasMore": false, "snapshotRequired": false }
```

- `cursor` is an opaque string (today the decimal `seq`). `since` missing or `"0"` means from the start.
- `limit` default 200, maximum 500. A page is also capped at 4 MiB of ciphertext.
- Results are ordered by `seq`. A record changed twice appears once, at its latest `seq`.
- `snapshotRequired: true` (with no changes) means the cursor is older than compaction allows (section 7). The device
  must discard its cursor and pull from `since=0`; it keeps its local data and merges.
- `304`-style shortcut: `If-None-Match: <cursor>` returns `204` when nothing is newer.

### 5.2 Push

`POST /v1/sync/changes` ->

```json
{ "changes": [ { "objectId": "...", "kind": "outcome", "hlc": "...", "deleted": false,
                 "ciphertext": "<base64>" } ] }
```

Response `200`:

```json
{ "results": [ { "objectId": "...", "hlc": "...", "status": "accepted|duplicate|superseded|rejected",
                 "seq": 4712, "code": null, "storedHlc": null } ],
  "cursor": "4712" }
```

- Up to 100 records and 8 MiB per request. Each record is judged alone; one bad record does not fail the batch.
  The HTTP status is `200` when the request itself was valid.
- Idempotent by `(object_id, hlc)`: the same push twice returns `duplicate` for the second.
- `rejected` carries a `code` from section 11.
- A push never blocks on the pull side. The client pulls after pushing to see `superseded` winners.
- "SYNCED" in the UI means: the record's `status` was `accepted` or `duplicate` and no later local change exists.

### 5.3 Status

`GET /v1/sync/status` -> `{ objectCount, bytesStored, byteCeiling, oldestTombstoneAt, cursor, frozenUntil|null, deviceCount }`.
Used for the Settings row. It reveals only what the server already knows. `byteCeiling` is the safety net of section 7.3; the app never shows it. **Hours stored cannot come from the server** (it cannot read durations): the app sums them from its own synced meetings.

### 5.4 Silent push

After an accepted push the server may send a silent APNs notification (`content-available`) to the account's other
devices with sync on: `{aps: {"content-available": 1}, sync: 1}`. **No object id, title or text in the push**
(same rule as contract-v3). Delivery is best effort and throttled to one per device per 30 s. The device pulls on
receipt, on foreground and on a timer; push is a hint, not the mechanism.

## 6. Tombstones

A delete is a record with `deleted = true`, empty ciphertext, and an `hlc`. It is stored like any record.

- Tombstones are kept **90 days** from `received_at`, then compacted (physically removed).
- Compaction must not resurrect data. A device that was offline longer than the tombstone window may still hold the
  object and push it back as an edit. Rule: the server records `compacted_through_seq` per account (the highest `seq`
  of any removed tombstone). A pull with `since < compacted_through_seq` answers `snapshotRequired: true`. A push from a
  device whose last acknowledged cursor is below `compacted_through_seq` is answered `409 {code: "snapshot_required"}`
  for the whole request; the device pulls a snapshot, merges, and pushes again.
- During that merge the device treats "present locally, absent on the server, cursor older than compaction" as
  **ambiguous**, not as new. It keeps the object and asks nothing; it pushes it again only if the person edits it.
  **OPEN T1:** whether an ambiguous object should be pushed back automatically. Recommended: no. The cost of a
  zombie meeting returning is higher than the cost of a stale one not syncing; the device shows it as "On this device only".
- **OPEN T2: a bound on `last_pull_cursor_seen`.** The server may compact only tombstones older than 90 days. It does not
  wait for every device. Recommended: compact on age alone; a device that is silent for 90 days gets a snapshot.

## 7. Quotas and size limits

Owner decision: the person-facing quota is in **hours of meetings stored in sync**, shown in the app the same way the
Cloud processing allowance is. Bytes are never shown. A hard byte ceiling per account exists only as a safety net.

### 7.1 Storage cap (hours)

| tier | stored in sync | |
|---|---|---|
| `personal` (Personal Cloud) | 200 h | TODO(product): placeholder |
| `business` (Business) | 1,000 h | TODO(product): placeholder |

"Hours stored" means the summed duration of the meetings whose synced text the account holds (tombstoned meetings do
not count). It is **not** hours of audio kept: audio never syncs. It is the hours of meeting the synced text
represents.

Who counts: **the device**, not the server. The server cannot read durations. Each `meeting` object carries
`durationSeconds` inside its ciphertext. The app sums the live (not deleted, synced) meetings it can see and compares
with the tier's cap, which it learns from `GET /v1/me` (`tier.syncHours`, new field, null for no sync). Consequence: a
modified client could exceed the cap in hours; the byte ceiling (7.3) bounds the damage. **OPEN Q2: is client-side
counting acceptable?** Recommended: yes, with the ceiling as the backstop. The alternative is a server-visible plaintext
`hours` field per meeting, which adds one more metadata item for the server to see (section 12). Do not do that.

At the cap:

- sync of **new** meetings pauses: they stay on the device as "On this device only", marked `local`;
- **nothing is deleted**, locally or on the service; edits to meetings already synced keep syncing;
- the app says how many hours are over, for example "12 hours over your 200. New meetings are not syncing." with the
  ways out: delete or let go of older synced meetings (Delete is a real delete everywhere, so offer "Remove from sync
  on this device"? **OPEN Q3**), or change plan;
- when hours drop under the cap the paused meetings sync, oldest unsynced first.

A meeting is counted in whole: it is either synced or paused. The one that crosses the cap is allowed.

It is shown like the processing allowance: a bar and "86 of 200 hours stored" in Settings > Cloud, next to the
processing line. Reuse the same component.

### 7.2 Separate from the Cloud processing allowance

These are two different allowances and must not share a number, a bar or a code:

| | what it limits | unit | resets | owner placeholder |
|---|---|---|---|---|
| Processing (contract-v3) | audio the service transcribes and writes up | hours per month shown, words counted by the service | each billing period | Standard 7 h, Business 18 h per month (Minimum 2 h), shown as the word limit / 9,000 rounded down |
| Storage (this section) | meetings kept in sync | hours stored | never; goes down when meetings are deleted | Personal 200 h, Business 1,000 h TODO(product) |

Note: contract-v3 counts processing in **words** (`personal` 70,000 and `business` 170,000 per month after migration 206, `entry` 18,000;
see `src/migrations/billing.ts`). At 150 words per minute that is 9,000 words an hour, so the app shows 7 h, 18 h and 2 h (words / 9,000, rounded down).
The app converts words to hours for display, so v3's seeded tiers need no change for this proposal. **Q4 is settled:** words stay the unit in v3 and hours are only the display.

Using processing does not use storage, and the reverse. A meeting processed in the cloud and synced counts in both.

### 7.3 Byte budget and ceiling

Basis: 150 words per minute is 9,000 words per hour (the same constant as `WORDS_PER_AUDIO_MINUTE`, contract-v3).
Sizes below are **computed from the design (SYNC_DESIGN section 3), not measured**; measuring real meetings is a task in
phase 3 and the table is to be replaced by the result.

Per hour of meeting, plaintext before encryption:

| part | arithmetic | bytes |
|---|---|---|
| transcript text | 9,000 words x 6 bytes (5 letters plus a space, UTF-8 mostly 1 byte; Danish and German a little more) | 54,000 |
| line metadata (`lines`) | about 300 lines (one every 12 s) x 80 bytes (id, start, end, speaker name, confidence, JSON keys) | 24,000 |
| corrections (`edits`) | 5 percent of lines, 15 x 300 bytes | 4,500 |
| outcome | a few KB (summary, decisions, actions) | 4,000 |
| notes and typed notes | | 2,000 |
| ticks, tag, markers, gaps | | 1,000 |
| `meeting` object (title, times, attendees up to 8, consent record) | | 2,000 |
| **plaintext total** | | **about 91,500** |

Encryption and storage overhead per record: version 1 + key id 4 + nonce 12 + tag 16 = 33 bytes, times about 22 records
per hour (1 meeting, 1 outcome, 1 notes, 1 ticks, 2 line chunks, about 15 edits, 1 more) = about 700 bytes. Bucket
padding to 1 KiB (OPEN M1) adds on average 512 bytes per record, about 11,000 bytes. Database row and index overhead on
the server is not counted as stored ciphertext but is real: assume the same again.

| | bytes per hour |
|---|---|
| plaintext | 91,500 |
| encryption overhead | 700 |
| padding, if adopted | 11,000 |
| **ciphertext, worst case** | **about 103,000** |
| design budget (round up 1.5x for longer words, other languages, heavier notes) | **150,000 (about 150 KB per hour)** |

Compression of the plaintext before encryption would cut this by about half; it is not assumed here. (Compression of
secret data before encryption can leak through size; with size already visible and a single author, the risk is small,
but decide before using it. **OPEN Q5.**)

| tier | cap | byte budget at 150 KB per hour | **hard ceiling** (10x budget, rounded) |
|---|---|---|---|
| `personal` | 200 h | 30 MB | **300 MB** |
| `business` | 1,000 h | 150 MB | **1.5 GB** |

The ceiling is enforced by the server on push (`quota_bytes`, per-record result). **The app never shows it.** It exists so
that a bug or a modified client cannot fill the disk. A normal account is at about a tenth of it when at its hour cap.
If an account reaches the ceiling the client treats it like the cap: new meetings pause, nothing is deleted, and the app
says "Storage is full on the service. Contact support." because the hours figure cannot explain it. That should never
happen; log it.

### 7.4 Other limits

| limit | default | code |
|---|---|---|
| `ciphertext` per record | 2 MiB | `too_large` (`413`-like per-record result) |
| records per push | 100 | `400` |
| bytes per push | 8 MiB | `413` |
| objects per account | 100,000 | `quota_objects` |
| bytes stored per account | the tier's ceiling in 7.3 | `quota_bytes` |
| push requests per account | 120 per minute | `429` |
| pull requests per account | 240 per minute | `429` |
| devices per account | 10 active | `device_limit` |

Objects: 22 per hour, so 100,000 objects is about 4,500 hours, above the 1,000 h Business cap with room to spare.
Lines are chunked (SYNC_DESIGN section 3) so no record nears 2 MiB. When a limit is hit the client stops pushing the
affected records, keeps them local, and shows one quiet line; nothing is dropped.

**OPEN Q1 (resolved in form, numbers open):** quotas are in hours; the hour caps and ceilings above are placeholders
(TODO(product)). Revisit with measured sizes.

Rate limits use the existing `rate_events` limiter with per-account keys `sync_push` and `sync_pull`. Responses are
`429 {code: "rate_limited", retryAfterSeconds}` with `Retry-After`.

## 8. What counts against the plan

Sync does **not** consume processing words (contract-v3). The sync allowance is the storage cap in section 7.1.
**P1 (resolved by the owner): all Cloud plans sync, Personal and Business.** The trial no longer exists, so there is
no trial case. Add `tiers.sync_hours` (null means no sync); `personal` 200, `business` 1,000 (placeholders). Free users
without a plan have no sync (`no_plan`). The `trial` tier row of contract-v3 is not used by sync and should be removed
when the trial is removed.

## 9. Plan lapse, freeze, export

States, from the subscription (contract-v3 `status`):

| plan | sync |
|---|---|
| `active`, `grace`, `billing_retry` | works |
| `expired`, `revoked`, or no plan | **frozen** from the moment the entitlement ends |

While frozen:

- all `/v1/sync/*` writes: `402 {code: "sync_frozen", frozenUntil, exportUntil}`;
- `GET /v1/sync/changes` and `GET /v1/sync/export` **still work** until `frozenUntil` (read-only). A person who lets the
  plan lapse can still get every device up to date from the server;
- nothing is deleted. The client removes nothing locally and shows the paused state T-28 describes.

If the plan returns within 90 days, sync resumes from the cursors. Devices merge as usual.

After 90 days (`frozenUntil`):

- **Export window:** 30 more days (`exportUntil`) in which only `GET /v1/sync/export` works. **OPEN L1:** is a further
  30 days wanted? The owner's decision is "90 days frozen then export is offered"; this contract reads that as 90 days
  frozen, then the export offer, then erasure. Recommended: 30 days export window, with one email at day 60 of the freeze,
  day 85, and day 119. The wording of those emails needs counsel.
- Then all objects for the account are deleted. The account itself stays. A `sync_erased_at` timestamp is kept.

`GET /v1/sync/export` -> a stream of the same records as the pull (ciphertext). The server cannot make a readable
export. The **app** decrypts and writes it (Markdown and the existing exports). This is a consequence of E2EE, and is a
legal question: see the brief.

Where the lapse is detected: the existing Apple notifications handler (EXPIRED, GRACE_PERIOD_EXPIRED, REFUND, REVOKE)
sets `sync_frozen_at`. A daily job computes `frozenUntil` and `exportUntil` and erases.

## 10. Deletion

| action | route | effect on the server |
|---|---|---|
| Delete one meeting on a device | `POST /v1/sync/changes` with tombstones for its objects | tombstones, 90 days, then compaction |
| Turn sync off, keep the synced copy | none; the device stops. | nothing changes; the server copy stays and ages with the plan |
| Turn sync off, **delete my synced copy** | `DELETE /v1/sync/data` | all of this account's objects erased at once, including tombstones; `sync_erased_at` set; other devices get `410 {code: "sync_erased"}` on their next call and switch sync off locally, keeping their local data |
| Sign out | `POST /v1/auth/logout` | revokes this session and device; synced data stays |
| Revoke another device | `DELETE /v1/devices/{id}` | that device is cut off; data stays |
| Delete the account | `DELETE /v1/accounts/me` | erases everything, including all synced objects, devices and `sync_*` rows, in the same transaction as today's deletion; the contract-v3 text "erases the account, its sessions, devices..." now includes sync objects |
| Per-device retention | none | nothing; local copy only, never a tombstone |

`DELETE /v1/sync/data` is a real erase (hard delete, then `VACUUM`-level guarantees are the host's, see the open
question below). It requires `{confirm: "delete synced copy"}` in the body and answers `202` if it runs as a job,
`204` when done.

**OPEN E1: backups.** If the host keeps database backups, erased ciphertext lives on in them until they expire.
Because the data is ciphertext and the key is not on the server, this is much weaker than plaintext, but it is not
nothing. Recommended: state the backup retention in the policy (the host decides it; unknown today), and prefer a
backup window of 35 days or less. Not verifiable from the repo.

## 11. Errors

JSON `{error, code, ...}`.

| status | code | meaning |
|---|---|---|
| 400 | `bad_request`, `device_required`, `too_many_records` | |
| 401 | `unauthorized` | |
| 402 | `no_plan`, `sync_frozen` | see sections 8 and 9 |
| 403 | `account_required`, `device_revoked` | |
| 404 | `not_found` | |
| 409 | `snapshot_required` | section 6 |
| 410 | `sync_erased` | synced copy was deleted; stop syncing |
| 413 | `too_large`, `batch_too_large` | |
| 422 | `clock_ahead`, `bad_ciphertext_version`, `bad_object_id`, `bad_kind` | |
| 426 | `upgrade_required` | `MIN_CLIENT_VERSIONS`, as v3 |
| 429 | `rate_limited`, `quota_objects`, `quota_bytes`, `device_limit` | quota codes are per record in a push result |
| 503 | `sync_unavailable` | the service has sync switched off (`ENABLE_SYNC=0`) |

Per-record codes inside a `200` push response: `too_large`, `quota_objects`, `quota_bytes`, `clock_ahead`,
`bad_ciphertext_version`, `bad_object_id`, `bad_kind`.

## 12. What the server can see, and cannot

**Cannot see (ciphertext):** titles, tags, outcome text, notes, transcript text, corrections, speaker names, ticks,
which action items exist, dates and times inside a meeting, calendar links, consent records, voice prints (never
uploaded), audio (never uploaded).

**Can see:**

| item | why it is visible | acceptable? |
|---|---|---|
| account id, email or Apple id, plan | needed to sign in and bill; already held | yes (already in the policy) |
| object ids and meeting ids | the server must key records | yes: random ids, no content |
| `kind` of each object | needed for chunking limits and for debugging | acceptable; reveals the shape (e.g. that a meeting has notes) |
| `size` of each record | storage and quotas | **partly**: size correlates with meeting length and whether notes exist. See OPEN M1. |
| `received_at`, `hlc` wall time | ordering | **partly**: reveals when the person worked, and how long after a meeting. Meeting time is not sent, but a new meeting's first record arrives soon after it ends. |
| count of objects and meetings | quotas | yes |
| device names, platform, app version, last seen | device list | acceptable if disclosed (D1) |
| `origin_device_id` per record | "FROM MAC" tag | acceptable; reveals which device created what |
| IP address and request timing | any HTTP service | yes (already in the policy) |
| deletes, and when | tombstones | reveals that and when a meeting was deleted |

**OPEN M1: padding and batching to blunt size and timing leaks.** Options: pad ciphertext up to 1 KiB buckets; delay
pushes randomly up to a minute; push `meeting` and `outcome` in one batch. Recommended: bucket padding (cheap), no
random delay (it makes "SYNCED" feel broken), and say in the policy that the service sees sizes and times. This is a
product choice with a small privacy gain; counsel should see it listed (SYNC_LEGAL_BRIEF).

**OPEN M2: should the server keep `origin_device_id`?** It exists only so a device can show where a meeting came
from. It could be a field inside the ciphertext instead. Recommended: move it inside the ciphertext for `meeting`
objects (the device already writes it there per SYNC_DESIGN) and drop the server column. Then the server cannot tell
which device made which change. Cost: none that the UI needs. Take this.

The server also learns nothing about voice prints, because they are not uploaded. Speaker names are text inside
`speakers` or `lines`/`edits` ciphertext.

## 13. Keys (service side)

The service stores no data key, no recovery code and no key hint. It stores per account one record so a new
device can tell whether sync was ever set up and, with the recovery code, recover the key (the record **is** a
ciphertext of the data key; it is not "non-secret"):

`PUT /v1/sync/keyring` `{keyringVersion, wrappedKeyBlobs: [ {keyId, wrapped: <base64>} ]}` / `GET /v1/sync/keyring`.

`wrapped` is the data key encrypted by the client with a key the service does not have (the recovery-code-derived key).
It lets a new device recover with the recovery code without iCloud Keychain. This is **a stored, offline-guessable
ciphertext of the data key**: its strength is the recovery code's entropy. SYNC_DESIGN section 8 sets the code at
128 bits so this is safe against guessing.

**OPEN K1: store the code-wrapped data key on the server at all?** Without it, a person who loses all devices and the
iCloud Keychain loses everything even though they wrote the code down; with it, the code alone is enough. **Decided by
the owner: store it** (128-bit code, Argon2id-derived wrapping key), as the client does today. It stays **pending
counsel** (SYNC_LEGAL_BRIEF item 32: do they accept it as "the server cannot read"). The client writes it on the first
device's enable and on every new recovery code; it is erased with "delete my synced copy" and with the account. What the
server can do with it, how strong it is and what changes if it is dropped: SYNC_CRYPTO.md section 5.

The iCloud Keychain path (wrapping key shared between a person's Apple devices) never touches the service.

## 14. Versioning

- Responses carry `X-Skjald-Api: 4` once sync is enabled on the service. Routes outside `/v1/sync` and `/v1/devices` keep
  v3 behaviour.
- `ciphertext` byte 0 is the **record format version** (1). A reader that sees a higher version keeps the record
  untouched and shows "needs a newer Skjald". It never drops it. The server rejects only unknown versions it is told to
  (`MIN_CIPHERTEXT_VERSION`), never newer ones.
- `kind` is an enum on the server; adding a kind needs a server release before clients use it. An unknown kind is
  `422 bad_kind`. Clients ignore unknown kinds they receive.
- `MIN_CLIENT_VERSIONS` applies; `426` for sync routes when the client is too old to merge safely.
- `ENABLE_SYNC=0` (default until launch) makes `/v1/sync/*` answer `503`.

## 15. Operations

- Tables (names proposed, not a migration): `devices`, `sync_objects` (PK `account_id, object_id`; index on
  `account_id, seq`), `sync_state` (per account: `next_seq`, `compacted_through_seq`, `frozen_at`, `frozen_until`,
  `export_until`, `erased_at`, `keyring`).
- `seq` assignment must be gap-tolerant but monotonic per account. Use one counter row per account, updated in the
  same transaction as the insert.
- Metrics: pushes, accepted, superseded, rejected by code, bytes stored (total only; **no per-account breakdown in logs
  that identifies content**), pull latency, compaction counts.
- Logs never contain ciphertext, object ids or device names. Account id and counts only.
- Daily jobs: tombstone compaction (90 days), freeze evaluation, export-window emails, final erase.
- Deploy notes belong in `cloud/docs/DEPLOY.md` when built.

## 16. OPEN list (summary)

| id | question | recommended |
|---|---|---|
| D1 | device name stored in clear | yes, renameable, disclosed |
| H1 | clock skew bound | reject over 24 h ahead |
| T1 | push back "ambiguous" objects after a snapshot | no |
| T2 | wait for slow devices before compacting | no; age only |
| Q1 | quota numbers | form decided (hours); numbers are TODO(product) placeholders |
| Q2 | hours counted on the device, server has only a byte ceiling | yes |
| Q3 | what the person can do at the cap besides change plan | delete older meetings; per-device removal from sync not offered in v1 |
| Q4 | processing numbers in hours vs v3 words | settled: v3 keeps words, the app shows words / 9,000 as hours |
| Q5 | compress before encrypting | no in v1 |
| L1 | length of export window after the 90-day freeze | 30 days, with emails |
| E1 | host backup retention of erased ciphertext | state it; aim for 35 days or less |
| M1 | padding to blunt size and timing | bucket padding, no delay |
| M2 | keep `origin_device_id` on the server | no; move inside the ciphertext |
| K1 | store a recovery-code-wrapped data key on the server | yes, with 128-bit code |
| R1 | region of sync storage | **resolved: EU.** Host and region name still to be written down (TODO(owner)) |
| R2 | **Cloud processing region.** Processing goes through OpenRouter, which cannot pin a region (contract-v3, policy line 66, CLOUD_PRIVACY Q3). EU sync storage does not make Cloud processing EU. | see below |

## 17. Not covered here

- Cloud processing jobs (v3, unchanged). A processed meeting's outcome syncs like any other.
- Search over synced data on the server. Impossible under E2EE; each device searches its own copy.
- Sharing a meeting with another account. Not in scope.
- Multi-user team accounts. Not in scope.
- The Mac/Windows client work, beyond noting they share `skjald-core`.

### R2: options for the Cloud processing region (OPEN, separate from sync)

EU storage of synced data is decided. Processing is a different data flow: audio and transcript text leave the
service for OpenRouter and an upstream provider it picks, region not pinned. The copy must not say "EU" for processing
unless one of these is true:

| option | what it means | cost / risk |
|---|---|---|
| A. Say so | keep OpenRouter, state plainly that processing is not limited to the EU (as the policy does now) | honest, cheapest; weakest for EU customers; counsel to confirm the wording |
| B. EU-only providers | route to providers with an EU region or EU-only endpoint, directly rather than via OpenRouter; or use OpenRouter provider routing if it can restrict to EU providers (not verified) | integration and cost work per provider; model choice narrows |
| C. Self-host or host the models in the EU | run speech and the outcome model on EU infrastructure (the service already runs sherpa-onnx for diarization) | highest cost and ops; best claim; see docs/MODEL_HOSTING.md |
| D. Device only for EU-sensitive users | offer on-device processing as the EU-clean path and label Cloud processing honestly | already exists; no change to Cloud |

Recommended: A now (accurate), decide B or C before marketing Cloud as EU. Owner to choose. Not verified: whether
OpenRouter can pin providers by region.
