-- Phase 4: real recording start/end (meetings.created_at/updated_at are
-- DB-write timestamps, not the actual meeting window) so calendar events can
-- be time-matched against when the recording actually happened.
ALTER TABLE meetings ADD COLUMN started_at TEXT;
ALTER TABLE meetings ADD COLUMN ended_at TEXT;
