-- How many people are expected in the recording, chosen before it starts.
-- NULL means work it out from the audio (the old behaviour).
ALTER TABLE meetings ADD COLUMN expected_speaker_count INTEGER;
