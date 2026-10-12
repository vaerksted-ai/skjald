-- Numbered just before 20261012010000 (sync) on purpose: that migration's test asserts it is the newest, and these two columns are
-- independent of it. sqlx applies any migration it has not run, in whatever order the numbers fall.
-- Which speech engine(s) and language read each meeting. Additive and nullable: a meeting from before this
-- change has NULL in both and the processing record falls back to the engine chosen in Settings.
-- `transcription_engines`: provider keys in the order they were first used ("localWhisper", "localWhisper,hviske"),
--   comma separated; a take that changed language part-way is read by more than one.
-- `transcription_language`: the language the meeting was read in: the chosen code ("da"), or for auto-detect the
--   codes the engine heard, comma separated ("da,en"); NULL when nothing was heard or it is not known.
ALTER TABLE meetings ADD COLUMN transcription_engines TEXT;
ALTER TABLE meetings ADD COLUMN transcription_language TEXT;
