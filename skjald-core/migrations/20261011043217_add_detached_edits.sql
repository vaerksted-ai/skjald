-- Corrections that a re-transcription could not carry over to a new line.
--
-- "Transcribe again" replaces every `transcripts` row with new line ids, and `transcript_edits`
-- rows cascade away with their line. Where a correction still fits a new line (same time, same
-- engine text) it is moved onto it. Where it does not, it is parked here, whole, instead of being
-- dropped, so the person's words stay retrievable. See `whisper/carry_over.rs`.
--
-- Deliberately no foreign key to transcripts: the line it belonged to is gone. It goes with its
-- meeting (and with erasure / "Delete everything").
CREATE TABLE IF NOT EXISTS transcript_edits_detached (
    meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
    old_line_id TEXT NOT NULL,
    -- What the engine had written for the old line, and where it sat in the recording.
    original_text TEXT NOT NULL,
    line_start REAL,
    line_end REAL,
    -- Who spoke the old line (so erasing a person can remove what they said).
    line_speaker_id TEXT REFERENCES speakers(id) ON DELETE SET NULL,
    -- The correction as the person left it (either part may be NULL, as in transcript_edits).
    text TEXT,
    speaker_id TEXT REFERENCES speakers(id) ON DELETE SET NULL,
    edit_created_at TEXT NOT NULL,
    -- 'text_changed': a new line sits at the same time but the engine wrote other words.
    -- 'no_match': no new line covers that time.
    reason TEXT NOT NULL,
    detached_at TEXT NOT NULL,
    PRIMARY KEY (meeting_id, old_line_id)
);
CREATE INDEX IF NOT EXISTS idx_transcript_edits_detached_meeting ON transcript_edits_detached(meeting_id);
