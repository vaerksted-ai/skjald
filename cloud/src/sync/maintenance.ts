import type { Config } from "../config.js";
import type { Pool } from "../db.js";
import { log } from "../log.js";
import { eraseAccountData } from "./store.js";
import { syncStanding } from "./entitlement.js";

const DAY = 86400_000;

/**
 * Tombstones older than SYNC_TOMBSTONE_DAYS are physically removed (age only, contract OPEN T2). The account's compacted_through_seq
 * rises to the highest removed seq, so a cursor older than that gets snapshotRequired and a push from a device that has not
 * caught up is answered 409: compaction cannot resurrect a deleted meeting. Returns the number of tombstones removed.
 */
export async function compactTombstones(pool: Pool, cfg: Config, now: Date): Promise<number> {
  const before = new Date(now.getTime() - cfg.SYNC_TOMBSTONE_DAYS * DAY);
  const { rows } = await pool.query(
    `WITH del AS (DELETE FROM sync_objects WHERE deleted AND received_at < $1 RETURNING account_id, seq),
          agg AS (SELECT account_id, count(*)::int AS n, max(seq) AS top FROM del GROUP BY account_id)
     UPDATE sync_state s SET object_count = s.object_count - agg.n, compacted_through_seq = GREATEST(s.compacted_through_seq, agg.top)
       FROM agg WHERE s.account_id = agg.account_id RETURNING agg.n`,
    [before],
  );
  return rows.reduce((n, r) => n + Number(r.n), 0);
}

/**
 * For every account holding synced data: stamps or clears the freeze (syncStanding does it), and erases the data once the export
 * window has ended (contract section 9). The account itself stays; `erased_at` is kept.
 */
export async function evaluateFreezes(pool: Pool, cfg: Config, now: Date): Promise<{ frozen: number; erased: number }> {
  const { rows } = await pool.query<{ account_id: string }>("SELECT account_id FROM sync_state WHERE object_count > 0");
  let frozen = 0;
  let erased = 0;
  for (const r of rows) {
    const st = await syncStanding(pool, cfg, r.account_id, now);
    if (st.mode !== "frozen") continue;
    frozen++;
    if (now >= st.exportUntil) {
      await eraseAccountData(pool, r.account_id, now);
      erased++;
    }
  }
  return { frozen, erased };
}

/** Devices whose session is gone (sign-out, expiry sweep) are stamped revoked. */
export async function stampRevokedDevices(pool: Pool, now: Date): Promise<number> {
  const r = await pool.query("UPDATE devices SET revoked_at = $1 WHERE revoked_at IS NULL AND session_id IS NULL", [now]);
  return r.rowCount ?? 0;
}

/** One maintenance pass. Errors are logged, never thrown. Counts only: no account, object or device names in the log. */
export async function syncMaintenanceOnce(pool: Pool, cfg: Config, now: Date = new Date()): Promise<void> {
  for (const [name, fn] of [
    ["sync_compact", () => compactTombstones(pool, cfg, now)],
    ["sync_freeze", () => evaluateFreezes(pool, cfg, now).then((r) => r.erased)],
    ["sync_revoked_devices", () => stampRevokedDevices(pool, now)],
  ] as const) {
    try {
      const n = await fn();
      if (n) log("info", "sweep", { step: name, rows: n });
    } catch (e) {
      log("error", "sweep_failed", { step: name, error: (e as Error).message });
    }
  }
}

export function startSyncMaintenance(pool: Pool, cfg: Config): () => void {
  const t = setInterval(() => void syncMaintenanceOnce(pool, cfg), cfg.SYNC_MAINTENANCE_INTERVAL_SECONDS * 1000);
  t.unref();
  void syncMaintenanceOnce(pool, cfg);
  return () => clearInterval(t);
}
