-- Erasure requests ("someone asked to be removed"): a receipt of what was done.
--
-- A receipt records counts, the mode and when. It deliberately stores NEITHER
-- the searched name NOR anything that identifies who asked: the point of the
-- request is that the name is gone, and a receipt that kept it would keep it.
-- Held sessions are listed by id only; their titles are looked up when the
-- receipt is shown (a held session's title is not scrubbed and may itself
-- contain the name, so the receipt does not copy it).
CREATE TABLE IF NOT EXISTS erasure_receipts (
    id TEXT PRIMARY KEY,
    applied_at TEXT NOT NULL,
    -- 'replace' | 'removeLines' | 'deleteSessions'
    mode TEXT NOT NULL,
    sessions_acted INTEGER NOT NULL DEFAULT 0,
    lines_removed INTEGER NOT NULL DEFAULT 0,
    mentions_replaced INTEGER NOT NULL DEFAULT 0,
    outcomes_queued INTEGER NOT NULL DEFAULT 0,
    outcomes_blanked INTEGER NOT NULL DEFAULT 0,
    voice_prints_deleted INTEGER NOT NULL DEFAULT 0,
    other_records_scrubbed INTEGER NOT NULL DEFAULT 0,
    -- JSON array of meeting ids skipped because they are on legal hold.
    skipped_held TEXT NOT NULL DEFAULT '[]',
    -- 0 while the request is still being worked through (or was interrupted:
    -- running it again finishes it), 1 once every session has been handled.
    complete INTEGER NOT NULL DEFAULT 0
);

-- Which sessions an erasure touched, for the session's audit trail. Counts
-- only. A session deleted by an erasure is gone, and so is its row here.
CREATE TABLE IF NOT EXISTS meeting_erasures (
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    receipt_id TEXT NOT NULL REFERENCES erasure_receipts(id) ON DELETE CASCADE,
    applied_at TEXT NOT NULL,
    mode TEXT NOT NULL,
    lines_removed INTEGER NOT NULL DEFAULT 0,
    mentions_replaced INTEGER NOT NULL DEFAULT 0,
    -- 1 when the session matched but was left alone because it is on hold.
    held INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (meeting_id, receipt_id)
);

CREATE INDEX IF NOT EXISTS idx_meeting_erasures_meeting_id ON meeting_erasures(meeting_id);
