-- A take that Skjald Cloud could not write up yet (offline, no plan, hours used up, server trouble) waits on
-- the device and is retried (`cloud::waiting`). Purely additive: every column is nullable or defaulted, and
-- existing rows are untouched (NULL reason = not waiting).
--   cloud_wait_reason     offline | no_plan | quota | server | sign_in | unknown
--   cloud_wait_since      RFC3339, when it started waiting (kept across retries)
--   cloud_wait_attempts   uploads tried so far (drives the backoff)
--   cloud_wait_next_at    RFC3339, the earliest automatic retry for the transient reasons
--   write_on_phone        1 = the person chose "write it up on the phone instead": Cloud leaves it alone
ALTER TABLE meetings ADD COLUMN cloud_wait_reason TEXT;
ALTER TABLE meetings ADD COLUMN cloud_wait_since TEXT;
ALTER TABLE meetings ADD COLUMN cloud_wait_attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE meetings ADD COLUMN cloud_wait_next_at TEXT;
ALTER TABLE meetings ADD COLUMN write_on_phone INTEGER;
