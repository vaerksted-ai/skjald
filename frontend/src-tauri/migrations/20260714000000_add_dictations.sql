-- Persists finished dictation captures (push-to-talk transcription pasted at the cursor)
-- for the unified transcripts page, which lists both meetings and dictations together.
CREATE TABLE IF NOT EXISTS dictations (
    id TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    created_at TEXT NOT NULL,
    duration_ms INTEGER
);

CREATE INDEX IF NOT EXISTS idx_dictations_created_at ON dictations(created_at);
