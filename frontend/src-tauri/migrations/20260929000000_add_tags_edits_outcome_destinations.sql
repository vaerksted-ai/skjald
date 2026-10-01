-- Skjald v2: tags, the transcript correction overlay, and webhooks as
-- user-facing "destinations" that can send an outcome by tag rule.

-- One tag per meeting, free text, unique case-insensitively. meetings.tag and
-- webhooks.auto_tag reference tags(name) so renaming a tag renames it
-- everywhere and deleting one untags its meetings and drops its rule, without
-- either touching the meetings themselves.
CREATE TABLE IF NOT EXISTS tags (
    name TEXT PRIMARY KEY COLLATE NOCASE,
    created_at TEXT NOT NULL
);

ALTER TABLE meetings ADD COLUMN tag TEXT COLLATE NOCASE
    REFERENCES tags(name) ON UPDATE CASCADE ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_meetings_tag ON meetings(tag);

-- Corrections are an overlay: the original transcripts row is never
-- overwritten. text / speaker_id are each NULL when that part is unchanged.
-- line_id is transcripts.id.
CREATE TABLE IF NOT EXISTS transcript_edits (
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    line_id TEXT NOT NULL REFERENCES transcripts(id) ON DELETE CASCADE,
    text TEXT,
    speaker_id TEXT REFERENCES speakers(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (meeting_id, line_id)
);

-- Destinations. send_transcript maps onto the existing payload_mode
-- ('full_content' = transcript included) rather than a second column.
-- At most one rule per tag: the partial unique index makes a second
-- destination claiming the same tag a constraint error.
ALTER TABLE webhooks ADD COLUMN name TEXT;
ALTER TABLE webhooks ADD COLUMN send_consent INTEGER NOT NULL DEFAULT 1;
ALTER TABLE webhooks ADD COLUMN auto_tag TEXT COLLATE NOCASE
    REFERENCES tags(name) ON UPDATE CASCADE ON DELETE SET NULL;

CREATE UNIQUE INDEX IF NOT EXISTS idx_webhooks_auto_tag ON webhooks(auto_tag) WHERE auto_tag IS NOT NULL;

-- Ties an outcome delivery back to its meeting, so a session can show what was
-- sent where, and whether a re-send is outcome.created or outcome.updated.
ALTER TABLE webhook_deliveries ADD COLUMN meeting_id TEXT REFERENCES meetings(id) ON DELETE SET NULL;
ALTER TABLE webhook_deliveries ADD COLUMN payload_hash TEXT;

CREATE INDEX IF NOT EXISTS idx_webhook_deliveries_meeting_id ON webhook_deliveries(meeting_id);

-- One outcome_ready notification per meeting, ever: claimed atomically like
-- transcription_webhook_dispatched_at.
ALTER TABLE meetings ADD COLUMN outcome_notified_at TEXT DEFAULT NULL;
