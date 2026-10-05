-- Skjald v2 recording extras, written once a recording is saved.

-- Who announced the recording, when, and in which wording. The wording is legal
-- copy chosen by device region, stored verbatim so the record stands on its own.
CREATE TABLE IF NOT EXISTS meeting_consent (
    meeting_id TEXT PRIMARY KEY REFERENCES meetings(id) ON DELETE CASCADE,
    announced_at TEXT NOT NULL,
    region TEXT NOT NULL,
    language TEXT NOT NULL,
    wording TEXT NOT NULL,
    created_at TEXT NOT NULL
);

-- "Mark this moment" during recording. t = seconds into the recording.
CREATE TABLE IF NOT EXISTS meeting_markers (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    t REAL NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_meeting_markers_meeting_id ON meeting_markers(meeting_id);

-- Stretches the recording did not capture (a phone call took the microphone),
-- shown in the transcript as "Gap · 1 min 40 · call".
CREATE TABLE IF NOT EXISTS meeting_gaps (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    t REAL NOT NULL,
    duration REAL NOT NULL,
    reason TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_meeting_gaps_meeting_id ON meeting_gaps(meeting_id);

-- Notes typed during a recording, each stamped with its moment in the recording.
-- Kept apart from AI-written text; merged into the outcome.
CREATE TABLE IF NOT EXISTS meeting_typed_notes (
    id TEXT PRIMARY KEY,
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    t REAL NOT NULL,
    text TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_meeting_typed_notes_meeting_id ON meeting_typed_notes(meeting_id);
