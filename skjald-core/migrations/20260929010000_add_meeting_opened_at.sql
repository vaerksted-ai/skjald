-- When the user first opened a session. A session whose outcome is written but
-- was never opened shows "New" on the Home timeline.
ALTER TABLE meetings ADD COLUMN opened_at TEXT DEFAULT NULL;
