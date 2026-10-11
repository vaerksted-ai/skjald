-- Sync foundation (T-28, docs/SYNC_DESIGN.md sections 2, 5 and 7). DORMANT: nothing reads or writes
-- any of this while the `sync_enabled` setting is off, which it always is today (no UI sets it).
--
-- Everything here is additive: new nullable columns and one new table. No existing row is
-- rewritten, no existing column or constraint changes, and no query that exists today looks at
-- these columns, so every existing query returns the rows it returned before.
--
-- Soft delete (`deleted_at`) is only the schema half. Until sync is switched on, every delete in
-- the app stays the hard delete it has always been, so `deleted_at` is NULL on every row.
-- `evicted_at` is the local-only marker for a retention sweep (never a tombstone; section 7).

ALTER TABLE meetings ADD COLUMN deleted_at TEXT;
ALTER TABLE meetings ADD COLUMN evicted_at TEXT;
-- The device that made the meeting (the random sync device id, never anything hardware-derived).
ALTER TABLE meetings ADD COLUMN origin_device_id TEXT;

ALTER TABLE outcome_ticks ADD COLUMN deleted_at TEXT;
ALTER TABLE transcript_edits ADD COLUMN deleted_at TEXT;
ALTER TABLE meeting_typed_notes ADD COLUMN deleted_at TEXT;
ALTER TABLE tags ADD COLUMN deleted_at TEXT;

-- One row per synced object that changed on this device (coalesced: the engine pushes the
-- object's current state, so only the latest change per object matters).
--   kind, object_id  the contract's object address (sync/journal.rs ObjectKind)
--   hlc              the clock of the latest local change (fixed width, sorts as a string)
--   op               'upsert' or 'delete' (a delete is a tombstone)
--   dirty            1 until the server has acknowledged this hlc
--   acked_hlc        the last hlc the server acknowledged for this object
CREATE TABLE IF NOT EXISTS sync_journal (
    kind TEXT NOT NULL,
    object_id TEXT NOT NULL,
    hlc TEXT NOT NULL,
    op TEXT NOT NULL CHECK (op IN ('upsert', 'delete')),
    dirty INTEGER NOT NULL DEFAULT 1,
    acked_hlc TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (kind, object_id)
);
CREATE INDEX IF NOT EXISTS idx_sync_journal_dirty ON sync_journal(hlc) WHERE dirty = 1;
