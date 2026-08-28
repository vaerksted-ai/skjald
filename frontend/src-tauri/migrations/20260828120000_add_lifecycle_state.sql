-- Session-recording lifecycle: promote the persisted meeting row to source of
-- truth for lifecycle state. Adds five additive nullable columns; backfills
-- pre-existing rows so every meeting has a resolvable state and the session
-- list can never render a blank row (Beat 2 of the shape spec).
--
-- Rollback: the additive columns stay on-device but are unread by the prior
-- binary. Idempotent; no data loss.
--
-- Writers: only `StateStore` (see T2). No other module mutates these columns.

ALTER TABLE meetings ADD COLUMN state TEXT;
ALTER TABLE meetings ADD COLUMN intent_source TEXT;
ALTER TABLE meetings ADD COLUMN intent_at TEXT;
ALTER TABLE meetings ADD COLUMN failure_reason TEXT;
ALTER TABLE meetings ADD COLUMN finalizing_stage TEXT;

-- Backfill per architecture §7:
--   ended_at IS NOT NULL              → saved (terminated cleanly)
--   started_at IS NOT NULL, no end    → failed / unknown (never terminated)
--   both null                         → failed / unknown (never got off the ground)
-- Surfacing pre-existing incomplete rows as `failed` matches Beat 2's
-- "never goes missing" guarantee — silently dropping them would reintroduce
-- the vanishing-session bug the bet is trying to fix.
UPDATE meetings SET state = 'saved'
    WHERE state IS NULL AND ended_at IS NOT NULL;

UPDATE meetings SET state = 'failed', failure_reason = 'unknown'
    WHERE state IS NULL AND (ended_at IS NULL);
