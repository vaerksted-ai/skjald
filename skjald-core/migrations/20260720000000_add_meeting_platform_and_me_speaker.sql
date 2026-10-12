-- Phase 3: persist the meeting_detector's platform signal so diarization can
-- gate online-meeting (mic/system split) vs. legacy local in-room behavior,
-- and seed the fixed "Me" pseudo-speaker used for mic-only VAD segments.
ALTER TABLE meetings ADD COLUMN platform TEXT;

INSERT OR IGNORE INTO speakers (id, display_name, voiceprint, embedding_model, created_at, updated_at)
VALUES ('speaker-me', 'Me', NULL, NULL, datetime('now'), datetime('now'));
