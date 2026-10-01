-- Consent record v4: whether everyone had to agree (strict region) and who did.
-- Old rows keep working: not strict, no participants listed.
ALTER TABLE meeting_consent ADD COLUMN strict INTEGER NOT NULL DEFAULT 0;
-- JSON array of { "name": "...", "agreed": true|false }.
ALTER TABLE meeting_consent ADD COLUMN participants TEXT NOT NULL DEFAULT '[]';
