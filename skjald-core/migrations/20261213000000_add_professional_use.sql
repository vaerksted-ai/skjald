-- Professional use (off by default): a meeting can be filed under a person or case, and marked as read
-- through before it is sent. Both columns are local to the device and are not part of the sync document.
-- `subject` is free text ("Person or case"); `reviewed_at` is when the person marked the write-up as
-- reviewed (NULL: still a draft).
ALTER TABLE meetings ADD COLUMN subject TEXT;
ALTER TABLE meetings ADD COLUMN reviewed_at TEXT;
