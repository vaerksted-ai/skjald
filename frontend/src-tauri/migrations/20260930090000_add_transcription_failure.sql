-- Why a recording's transcription stopped before the end of the audio, when
-- known (the last transcription error / chunk loss / drain stall of the live
-- session). NULL when it ran to the end, or the reason was never captured.
ALTER TABLE meetings ADD COLUMN transcription_error TEXT;

-- Seconds of audio the transcriber has looked at, when that is further than
-- the last transcript line (the rest of the recording was silent, so nothing
-- was appended). Set by "Transcribe the rest"; NULL otherwise.
ALTER TABLE meetings ADD COLUMN transcription_covered_until REAL;
