-- Skjald Cloud, per meeting. `cloud_choice` is the answer to "Use Cloud for this one" / "Keep on phone"
-- (1 / 0, NULL: not asked); it only matters while write-ups are set to "Ask each time".
-- `cloud_processed_at` is when Skjald Cloud's result was stored for the meeting (NULL: never), which
-- "Sent to Cloud this month" counts.
ALTER TABLE meetings ADD COLUMN cloud_choice INTEGER;
ALTER TABLE meetings ADD COLUMN cloud_processed_at TEXT;
