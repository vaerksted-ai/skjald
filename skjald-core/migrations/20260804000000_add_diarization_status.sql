-- Guaranteed-terminal-state diarization: gives api_save_transcript's bounded
-- wait (before the single transcription.completed webhook fires) something to
-- poll, and gives crash/quit mid-run a durable status to reconcile on next
-- launch instead of leaving diarization silently unresolved forever.
-- One of: pending | running | completed | failed | unavailable.
ALTER TABLE meetings ADD COLUMN diarization_status TEXT NOT NULL DEFAULT 'pending';
