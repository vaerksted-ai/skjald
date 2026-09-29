-- Where a session came from: 'recording' (default, including every session
-- before this column) or 'import' (Import audio). Imports read "Imported" on
-- the Home timeline and have no consent record.
ALTER TABLE meetings ADD COLUMN source TEXT NOT NULL DEFAULT 'recording';
