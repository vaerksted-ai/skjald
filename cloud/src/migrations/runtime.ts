import type { Migration } from "./types.js";

/**
 * Migrations for: job leases, cancellation, retention ledger, push tokens, outcome rate.
 * Reserved version range: 300 to 349 (350 to 399 is push.ts). Append only; never edit a step that has shipped.
 * They run after every lower-numbered step (the base steps 1 and 2 and any earlier range), so
 * they may reference tables created there.
 */
export const RUNTIME_MIGRATIONS: ReadonlyArray<Migration> = [
  {
    version: 300,
    name: "job_leases_cancel_retention",
    sql: `
-- Ownership: the instance that holds the audio runs the job. locked_by is set at upload and kept.
ALTER TABLE jobs ADD COLUMN IF NOT EXISTS locked_by text;
ALTER TABLE jobs ADD COLUMN IF NOT EXISTS heartbeat_at timestamptz;
-- Cancellation of a running job, seen by its owner at its next heartbeat or chunk boundary.
ALTER TABLE jobs ADD COLUMN IF NOT EXISTS cancel_requested boolean NOT NULL DEFAULT false;
-- Retention: content is purged at expires_at, the row stays as the usage ledger.
ALTER TABLE jobs ADD COLUMN IF NOT EXISTS content_purged_at timestamptz;
ALTER TABLE jobs ADD COLUMN IF NOT EXISTS finished_at timestamptz;
CREATE INDEX IF NOT EXISTS jobs_running_owner ON jobs (locked_by) WHERE status IN ('transcribing','writing');
CREATE INDEX IF NOT EXISTS jobs_unpurged_expiry ON jobs (expires_at) WHERE content_purged_at IS NULL AND expires_at IS NOT NULL;`,
  },
];
