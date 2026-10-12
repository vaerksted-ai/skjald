-- Records the original mis-transcribed form alongside the corrected term, captured by
-- post-edit correction detection (dictation paste -> user edit -> diff on next hotkey press).
ALTER TABLE dictionary ADD COLUMN misheard TEXT;
