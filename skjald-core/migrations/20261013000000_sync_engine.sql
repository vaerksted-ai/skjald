-- Sync engine (T-28, docs/SYNC_DESIGN.md sections 3, 5, 7, 9). DORMANT, like the foundation before it:
-- nothing reads or writes any of this while the `sync_enabled` setting is off, which it always is today.
--
-- ADDITIVE ONLY. One nullable column on `tags`, one defaulted column on `sync_journal`, and new tables.
-- No existing row is rewritten, no existing column or constraint changes, and no query that exists
-- today looks at any of it. `tags.id` stays NULL until sync is switched on (the engine gives every tag
-- a stable id then), so a database that never syncs is byte-for-byte what it was.

-- A stable id for a tag, so a rename is an update and not a delete plus a create (design 3.1). Random
-- per device; two devices that independently made "Sales" end up with the lower id (OPEN S1).
ALTER TABLE tags ADD COLUMN id TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS idx_tags_id ON tags(id) WHERE id IS NOT NULL;

-- 1 for a journal row the first-enable backfill created, so "Wi-Fi only" can hold exactly those back.
ALTER TABLE sync_journal ADD COLUMN backfill INTEGER NOT NULL DEFAULT 0;

-- The last state of each object the server is known to hold: set when a record is pulled and when a
-- push is acknowledged. It is how "never synced" is told from "absent on the server", and how a pulled
-- record that is not newer than what this device already has is skipped.
CREATE TABLE IF NOT EXISTS sync_remote (
    kind TEXT NOT NULL,
    object_id TEXT NOT NULL,
    hlc TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0,
    seq INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (kind, object_id)
);

-- What this device and the server last agreed on, per field (key 'f:<name>') and per set element
-- (key 'e:<item>'): the clock, and a hash of the value. Hashes, not text: no second copy of anything a
-- person said, so the erasure tools have nothing extra to scrub. A field whose value no longer matches
-- its hash was changed locally and is stamped with the local change's clock when it is pushed.
CREATE TABLE IF NOT EXISTS sync_base (
    kind TEXT NOT NULL,
    object_id TEXT NOT NULL,
    key TEXT NOT NULL,
    hlc TEXT,
    hlc2 TEXT,
    hash TEXT NOT NULL,
    anc TEXT NOT NULL DEFAULT '[]',
    PRIMARY KEY (kind, object_id, key)
);

-- Records pulled from the server that are not applied yet: waiting for the rest of a pull, for the
-- meeting they belong to, for a key this device does not have yet, or written by a newer Skjald.
-- Nothing in here is ever dropped because it could not be read; the ciphertext is kept as received.
CREATE TABLE IF NOT EXISTS sync_inbox (
    kind TEXT NOT NULL,
    object_id TEXT NOT NULL,
    hlc TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0,
    ciphertext BLOB,
    seq INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL DEFAULT 'new',
    note TEXT,
    received_at TEXT NOT NULL,
    PRIMARY KEY (kind, object_id)
);

-- The text a note had before a concurrent edit replaced it: "another version of this note". Kept until
-- the meeting goes.
CREATE TABLE IF NOT EXISTS sync_other_versions (
    note_id TEXT NOT NULL,
    meeting_id TEXT NOT NULL,
    hlc TEXT NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (note_id, hlc)
);
CREATE INDEX IF NOT EXISTS idx_sync_other_versions_meeting ON sync_other_versions(meeting_id);

-- Where each meeting stands with sync. 'synced' meetings count towards the hour cap (duration_seconds),
-- 'held_back' ones are over the cap and wait, 'evicted' ones were removed here by the retention schedule
-- (never tombstoned, never brought back), 'deleted_elsewhere' ones are under a legal hold and survived a
-- remote delete (they stop syncing).
CREATE TABLE IF NOT EXISTS sync_meetings (
    meeting_id TEXT PRIMARY KEY,
    state TEXT NOT NULL,
    duration_seconds REAL NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

-- Which transcript lines made up chunk n of a meeting when it was last pushed or applied, so a chunk
-- that is replaced removes exactly the lines it replaced.
CREATE TABLE IF NOT EXISTS sync_chunk_lines (
    meeting_id TEXT NOT NULL,
    chunk INTEGER NOT NULL,
    line_id TEXT NOT NULL,
    PRIMARY KEY (meeting_id, chunk, line_id)
);

-- A tag id that was merged into another one (two devices made the same tag independently).
CREATE TABLE IF NOT EXISTS sync_tag_alias (
    alias_id TEXT PRIMARY KEY,
    tag_id TEXT NOT NULL
);
