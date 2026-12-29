import type { Config } from "../config.js";
import type { Pool } from "../db.js";
import { RENEWAL_TOLERANCE_HOURS } from "../tiers.js";

const DAY = 86400_000;

export interface SyncState {
  nextSeq: number;
  compactedThroughSeq: number;
  objectCount: number;
  bytesStored: number;
  frozenAt: Date | null;
  frozenUntil: Date | null;
  exportUntil: Date | null;
  erasedAt: Date | null;
}

export type SyncStanding =
  | { mode: "active"; tierId: string; syncHours: number; byteCeiling: number; state: SyncState | null }
  /** The plan lapsed and there is synced data: writes are refused, reads work until frozenUntil, export until exportUntil. */
  | { mode: "frozen"; frozenUntil: Date; exportUntil: Date; state: SyncState }
  /** No sync plan and nothing stored. */
  | { mode: "none"; state: SyncState | null };

// eslint-disable-next-line @typescript-eslint/no-explicit-any
const stateFromRow = (r: any): SyncState => ({
  nextSeq: Number(r.next_seq),
  compactedThroughSeq: Number(r.compacted_through_seq),
  objectCount: Number(r.object_count),
  bytesStored: Number(r.bytes_stored),
  frozenAt: r.frozen_at,
  frozenUntil: r.frozen_until,
  exportUntil: r.export_until,
  erasedAt: r.erased_at,
});

export async function loadState(pool: Pool, accountId: string): Promise<SyncState | null> {
  const { rows } = await pool.query("SELECT next_seq, compacted_through_seq, object_count, bytes_stored, frozen_at, frozen_until, export_until, erased_at FROM sync_state WHERE account_id = $1", [accountId]);
  return rows[0] ? stateFromRow(rows[0]) : null;
}

/**
 * The best sync plan the account holds right now, from the same `subscriptions` rows billing uses (read only).
 * Works: active/grace inside their period, and billing_retry (contract section 9). Highest-ranked tier with a sync_plans row wins.
 */
export async function activePlan(pool: Pool, accountId: string, now: Date): Promise<{ tierId: string; syncHours: number; byteCeiling: number } | null> {
  const { rows } = await pool.query(
    `SELECT p.tier_id, p.sync_hours, p.byte_ceiling
       FROM subscriptions s
       JOIN sync_plans p ON p.tier_id = s.tier_id
       JOIN tiers t ON t.id = s.tier_id
      WHERE s.account_id = $1 AND ((s.status IN ('active','grace') AND s.period_end + (CASE WHEN s.status = 'active' AND s.will_renew THEN interval '${RENEWAL_TOLERANCE_HOURS} hours' ELSE interval '0' END) > $2) OR s.status = 'billing_retry')
      ORDER BY t.rank DESC LIMIT 1`,
    [accountId, now],
  );
  const r = rows[0];
  return r ? { tierId: r.tier_id, syncHours: Number(r.sync_hours), byteCeiling: Number(r.byte_ceiling) } : null;
}

/** When the entitlement ended: the latest period end in the past of a sync-capable subscription, else now. */
async function lapsedAt(pool: Pool, accountId: string, now: Date): Promise<Date> {
  const { rows } = await pool.query(
    `SELECT max(s.period_end) AS at FROM subscriptions s JOIN sync_plans p ON p.tier_id = s.tier_id WHERE s.account_id = $1 AND s.period_end <= $2`,
    [accountId, now],
  );
  return rows[0]?.at ? new Date(rows[0].at) : now;
}

/**
 * Where the account stands. Freezing is derived here (and swept daily by maintenance.ts) from the subscription rows, so the
 * Apple/Stripe handlers do not change: the moment a lapse is first seen, frozen_at is stamped; a returning plan clears it.
 */
export async function syncStanding(pool: Pool, cfg: Config, accountId: string, now: Date): Promise<SyncStanding> {
  const plan = await activePlan(pool, accountId, now);
  const state = await loadState(pool, accountId);
  if (plan) {
    if (state?.frozenAt) {
      await pool.query("UPDATE sync_state SET frozen_at = NULL, frozen_until = NULL, export_until = NULL WHERE account_id = $1", [accountId]);
      state.frozenAt = state.frozenUntil = state.exportUntil = null;
    }
    return { mode: "active", ...plan, state };
  }
  if (!state || state.objectCount === 0) return { mode: "none", state };
  let { frozenAt, frozenUntil, exportUntil } = state;
  if (!frozenAt || !frozenUntil || !exportUntil) {
    frozenAt = await lapsedAt(pool, accountId, now);
    frozenUntil = new Date(frozenAt.getTime() + cfg.SYNC_FREEZE_DAYS * DAY);
    exportUntil = new Date(frozenUntil.getTime() + cfg.SYNC_EXPORT_DAYS * DAY);
    await pool.query("UPDATE sync_state SET frozen_at = $2, frozen_until = $3, export_until = $4 WHERE account_id = $1", [accountId, frozenAt, frozenUntil, exportUntil]);
    Object.assign(state, { frozenAt, frozenUntil, exportUntil });
  }
  return { mode: "frozen", frozenUntil, exportUntil, state };
}
