-- Speaker diarization: global speaker identities, referenced by transcript rows.
-- Global (not scoped to a meeting) so a later voice-enrollment feature can match
-- a persisted voiceprint across meetings without another schema change; today
-- every diarization run still only creates fresh rows for that one meeting.
CREATE TABLE IF NOT EXISTS speakers (
    id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    voiceprint BLOB,
    embedding_model TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

ALTER TABLE transcripts ADD COLUMN speaker_id TEXT REFERENCES speakers(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_transcripts_speaker_id ON transcripts(speaker_id);
