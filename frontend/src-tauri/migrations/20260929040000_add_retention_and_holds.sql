-- Keep & delete: per-device retention settings, and legal holds.

-- Small key/value store for v2 settings that have no older home:
--   retention_audio / retention_text: '7d' | '30d' | '90d' | 'keep'
--   delete_audio_after_outcome:       'true' | 'false'
CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

-- A session on hold is never auto-deleted: it survives the schedule, a wipe and
-- a restore ("Use it when a session is evidence").
ALTER TABLE meetings ADD COLUMN held_at TEXT DEFAULT NULL;
