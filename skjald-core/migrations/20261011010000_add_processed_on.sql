-- Where a meeting's outcome was written: 'device' (this phone, iPad or Mac) or
-- 'cloud' (Skjald Cloud). Set by the two outcome writers when a write-up is
-- stored, and read by the Home row ("ON DEVICE" / "CLOUD") and the Session
-- tag. NULL for every meeting from before this column, and for a meeting with
-- no outcome yet: the UI then shows nothing rather than guessing.
ALTER TABLE meetings ADD COLUMN processed_on TEXT;
