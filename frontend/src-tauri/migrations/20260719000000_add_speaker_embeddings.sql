-- Per-meeting voice embedding samples backing each speaker's cached voiceprint
-- centroid. Kept as discrete rows (not blended in place) so the centroid is a
-- true average and can be recomputed/repaired later without having
-- irreversibly blended a bad sample into a single running mean.
CREATE TABLE IF NOT EXISTS speaker_embeddings (
    id TEXT PRIMARY KEY,
    speaker_id TEXT NOT NULL REFERENCES speakers(id) ON DELETE CASCADE,
    meeting_id TEXT REFERENCES meetings(id) ON DELETE SET NULL,
    embedding BLOB NOT NULL,
    embedding_model TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_speaker_embeddings_speaker_id ON speaker_embeddings(speaker_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_speaker_embeddings_speaker_meeting ON speaker_embeddings(speaker_id, meeting_id);
