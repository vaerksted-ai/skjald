-- The Apple Watch app's id for a recording it sent, so the same recording cannot become two
-- sessions (a retried transfer, or the phone app dying between import and acknowledgement).
-- Unique, and only where set: every other session leaves it NULL.
ALTER TABLE meetings ADD COLUMN watch_id TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS idx_meetings_watch_id ON meetings(watch_id) WHERE watch_id IS NOT NULL;
