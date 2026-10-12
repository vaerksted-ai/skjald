-- Quotes: a line (or a few) saved from a transcript, shown on the session page.
-- text and speaker_name are snapshots, so a quote stays readable if the line is
-- later re-transcribed or a voice is removed. line_id only points back to the
-- first line (NULL once it is gone).
CREATE TABLE IF NOT EXISTS quotes (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    line_id TEXT REFERENCES transcripts(id) ON DELETE SET NULL,
    start_seconds REAL NOT NULL,
    end_seconds REAL NOT NULL,
    speaker_name TEXT,
    text TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_quotes_meeting_id ON quotes(meeting_id, start_seconds);
