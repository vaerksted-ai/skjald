-- How many voices speaker separation heard on the call side, before the invitee limit folded any
-- away. NULL when the recording had no separate call track, or predates this column.
ALTER TABLE meetings ADD COLUMN call_voices INTEGER;
