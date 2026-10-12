-- Sync at scale and re-transcription (T-28, docs/SYNC_DESIGN.md sections 3.1 and 9). DORMANT like the rest of
-- sync: three NEW tables, nothing altered, nothing written to them while the `sync_enabled` setting is off.
--
-- sync_dirty: which parts of which meeting changed since the engine last compared them with what it agreed
-- with the service. It is filled by SQL triggers that the engine installs when sync is switched on and drops
-- when it is switched off (`sync::dirty`), so a database that does not sync has no trigger and no row, and
-- a write path nobody journaled (the recording save, the Watch import) is still noticed. `seq` counts the
-- changes, so the engine clears a mark only if nothing changed after it looked.
CREATE TABLE IF NOT EXISTS sync_dirty (
    meeting_id TEXT NOT NULL,
    grp TEXT NOT NULL,
    seq INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (meeting_id, grp)
) WITHOUT ROWID;

-- The generation of a meeting's transcript (design 3.1). Absent means the first one, whose chunk objects
-- keep the ids they always had. A re-transcription gets the clock value it was made at; the chunk objects of
-- a generation carry it in their id, so lines of different generations are never merged into each other.
CREATE TABLE IF NOT EXISTS sync_lines_gen (
    meeting_id TEXT PRIMARY KEY,
    gen TEXT NOT NULL
);

-- Ids of transcript lines that a re-transcription replaced. Only the ids (no text), so an edit that still
-- names one is recognised as an edit of a replaced line and parked, instead of waiting for a line that will
-- never come.
CREATE TABLE IF NOT EXISTS sync_retired_lines (
    meeting_id TEXT NOT NULL,
    line_id TEXT NOT NULL,
    PRIMARY KEY (meeting_id, line_id)
) WITHOUT ROWID;
