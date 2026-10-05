-- The timeline and session queries look up transcripts by meeting (last line end, every
-- line of one meeting). Only speaker_id was indexed, so each lookup scanned the table.
CREATE INDEX IF NOT EXISTS idx_transcripts_meeting_id ON transcripts(meeting_id, audio_end_time);
