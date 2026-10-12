import pg from "pg";
import { log } from "./log.js";
import type { Migration } from "./migrations/types.js";
import { ACCOUNTS_MIGRATIONS } from "./migrations/accounts.js";
import { BILLING_MIGRATIONS } from "./migrations/billing.js";
import { RUNTIME_MIGRATIONS } from "./migrations/runtime.js";
import { PUSH_MIGRATIONS } from "./migrations/push.js";
import { DIARIZE_MIGRATIONS } from "./migrations/diarize.js";
import { SYNC_MIGRATIONS } from "./migrations/sync.js";
import { TRANSCRIBE_MIGRATIONS } from "./migrations/transcribe.js";

export type Pool = pg.Pool;

export function createPool(url: string): Pool {
  const pool = new pg.Pool({ connectionString: url, max: 10 });
  // An idle connection the server drops (a restart, a failover) is reported as an 'error' event
  // on the pool. Without a listener Node throws it and the whole service dies; with one, pg
  // discards that connection and the next query opens a fresh one.
  pool.on("error", (e) => log("error", "db_pool_error", { error: e.message }));
  return pool;
}

/**
 * Ordered, append-only migrations. NEVER edit a step that has shipped: add a new one.
 * Step 1 is the pre-versioning schema, written idempotently, so a dev database that predates
 * `schema_migrations` simply re-runs it as a no-op and is then recorded as version 1.
 */
const BASE_MIGRATIONS: ReadonlyArray<Migration> = [
  {
    version: 1,
    name: "jobs",
    sql: `
CREATE TABLE IF NOT EXISTS jobs (
  id               uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  app_id           text NOT NULL,
  status           text NOT NULL DEFAULT 'queued',
  request          jsonb NOT NULL,
  audio_path       text,
  audio_seconds    double precision,
  transcribed_until double precision NOT NULL DEFAULT 0,
  transcript       jsonb,
  outcome          jsonb,
  error            text,
  cost_usd         numeric(12,6) NOT NULL DEFAULT 0,
  created_at       timestamptz NOT NULL DEFAULT now(),
  updated_at       timestamptz NOT NULL DEFAULT now(),
  expires_at       timestamptz
);
ALTER TABLE jobs ADD COLUMN IF NOT EXISTS language text;
ALTER TABLE jobs ADD COLUMN IF NOT EXISTS model text;
CREATE INDEX IF NOT EXISTS jobs_queue ON jobs (created_at) WHERE status = 'queued';
CREATE INDEX IF NOT EXISTS jobs_expiry ON jobs (expires_at) WHERE expires_at IS NOT NULL;`,
  },
  {
    version: 2,
    name: "installs_entitlements_usage",
    sql: `
CREATE TABLE installs (
  id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  token_hash    text NOT NULL UNIQUE,            -- hex SHA-256 of the bearer token; the token itself is never stored
  platform      text NOT NULL,
  app_version   text NOT NULL,
  created_at    timestamptz NOT NULL DEFAULT now(),
  last_seen_at  timestamptz NOT NULL DEFAULT now()
);
-- One subscription, one install: the original transaction id is stored hashed and is unique.
CREATE TABLE entitlements (
  install_id        uuid PRIMARY KEY REFERENCES installs(id) ON DELETE CASCADE,
  original_tx_hash  text NOT NULL UNIQUE,
  product_id        text NOT NULL,
  environment       text NOT NULL,
  period_anchor     timestamptz NOT NULL,        -- the subscription's original purchase date: monthly periods count from here
  expires_at        timestamptz,
  revoked           boolean NOT NULL DEFAULT false,
  updated_at        timestamptz NOT NULL DEFAULT now()
);
-- Kept after the job row is swept or deleted: quota must not reset when a result is picked up.
CREATE TABLE usage (
  job_id         uuid PRIMARY KEY,
  install_id     uuid NOT NULL REFERENCES installs(id) ON DELETE CASCADE,
  audio_seconds  double precision NOT NULL,
  on_trial       boolean NOT NULL,
  counted_at     timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX usage_install ON usage (install_id, counted_at);
-- Global spend per UTC day, for the kill switch. Survives job deletion.
CREATE TABLE daily_cost (
  day      date PRIMARY KEY,
  usd      numeric(14,6) NOT NULL DEFAULT 0
);
-- Rate limiting events: key is "ip:<salted hash>" or "jobs:<install id>". Pruned after 24 h.
CREATE TABLE rate_events (
  key  text NOT NULL,
  at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX rate_events_key ON rate_events (key, at);
ALTER TABLE jobs ADD COLUMN install_id uuid;
ALTER TABLE jobs ADD COLUMN est_seconds double precision;
CREATE INDEX jobs_install ON jobs (install_id) WHERE install_id IS NOT NULL;`,
  },
];

/**
 * Every migration in version order. Four agents add steps in parallel, each in its own file with a
 * reserved range (accounts 100-199, billing 200-299, runtime 300-349, push 350-399, diarize 400-499, sync 500-549), so no two
 * ever collide. Duplicate versions are a startup error.
 */
export const MIGRATIONS: ReadonlyArray<Migration> = [
  ...BASE_MIGRATIONS,
  ...ACCOUNTS_MIGRATIONS,
  ...BILLING_MIGRATIONS,
  ...RUNTIME_MIGRATIONS,
  ...PUSH_MIGRATIONS,
  ...DIARIZE_MIGRATIONS,
  ...SYNC_MIGRATIONS,
  ...TRANSCRIBE_MIGRATIONS,
].sort((a, b) => a.version - b.version);

{
  const seen = new Set<number>();
  for (const m of MIGRATIONS) {
    if (seen.has(m.version)) throw new Error(`duplicate migration version ${m.version} (${m.name})`);
    seen.add(m.version);
  }
}

/** Applies pending migrations, each in its own transaction, under an advisory lock so several instances can start together. */
export async function migrate(pool: Pool): Promise<void> {
  const client = await pool.connect();
  try {
    await client.query("SELECT pg_advisory_lock(7265791)");
    await client.query("CREATE TABLE IF NOT EXISTS schema_migrations (version int PRIMARY KEY, name text NOT NULL, applied_at timestamptz NOT NULL DEFAULT now())");
    const { rows } = await client.query<{ version: number }>("SELECT version FROM schema_migrations");
    const applied = new Set(rows.map((r) => r.version));
    for (const m of MIGRATIONS) {
      if (applied.has(m.version)) continue;
      try {
        await client.query("BEGIN");
        await client.query(m.sql);
        await client.query("INSERT INTO schema_migrations (version, name) VALUES ($1,$2)", [m.version, m.name]);
        await client.query("COMMIT");
      } catch (e) {
        await client.query("ROLLBACK").catch(() => {});
        throw new Error(`migration ${m.version} (${m.name}) failed: ${(e as Error).message}`);
      }
    }
  } finally {
    await client.query("SELECT pg_advisory_unlock(7265791)").catch(() => {});
    client.release();
  }
}
