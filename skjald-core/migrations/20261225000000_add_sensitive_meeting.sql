-- Professional use: a meeting can be marked sensitive. Its title is hidden in the list and in notifications,
-- and opening it asks for Face ID or the passcode. Local to the device, like `subject` and `reviewed_at`: not part
-- of the sync document and never sent to Skjald Cloud. 0 = not sensitive (every existing meeting).
ALTER TABLE meetings ADD COLUMN sensitive INTEGER NOT NULL DEFAULT 0;
