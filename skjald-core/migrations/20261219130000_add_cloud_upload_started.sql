-- When a meeting's audio started going up to Skjald Cloud (RFC3339), NULL when it never did.
-- Written the moment an upload starts, before the service answers, so a failed or cancelled upload
-- still marks the meeting as having touched Cloud. `cloud_jobs` is cleared when a job fails or is
-- cancelled, so it alone cannot say that, and without this the Session tag would read ON DEVICE for
-- a meeting whose audio may have left the device (migration 20261011010000_add_processed_on).
ALTER TABLE meetings ADD COLUMN cloud_upload_started_at TEXT;
