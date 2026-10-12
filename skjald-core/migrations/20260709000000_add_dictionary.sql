-- Shared vocabulary dictionary, contributed to and read by both meeting transcription
-- and dictation. COLLATE NOCASE on term means the two features merge into the same row
-- regardless of casing or which feature wrote it first.
CREATE TABLE IF NOT EXISTS dictionary (
    id TEXT PRIMARY KEY NOT NULL,
    term TEXT NOT NULL COLLATE NOCASE UNIQUE,
    source TEXT NOT NULL,
    frequency INTEGER NOT NULL DEFAULT 1,
    first_seen TEXT NOT NULL,
    last_seen TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_dictionary_last_seen ON dictionary(last_seen);
CREATE INDEX IF NOT EXISTS idx_dictionary_frequency ON dictionary(frequency);
