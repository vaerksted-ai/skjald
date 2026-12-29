import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import { createHash } from "node:crypto";
import { periodFor } from "./quota.js";

/** A pool or a single checked-out connection: standing() can run on either, so a caller holding a lock can keep every query on its own connection. */
export type Queryable = { query: Pool["query"] };

export interface Tier {
  id: string;
  name: string;
  wordsPerPeriod: number;
  rank: number;
}

export type SubStatus = "active" | "grace" | "billing_retry" | "expired" | "revoked";

export interface Subscription {
  id: string;
  accountId: string | null;
  originalTransactionId: string;
  productId: string;
  tierId: string | null;
  nextProductId: string | null;
  status: SubStatus;
  originalPurchaseDate: Date;
  periodStart: Date;
  periodEnd: Date;
  willRenew: boolean;
  environment: string;
  appAccountToken: string | null;
  lastNotificationAt: Date | null;
  /** Where it was bought: the App Store, or Stripe (a Mac or web install). */
  provider: "apple" | "stripe";
}

export const SUB_COLUMNS = `id, account_id, original_transaction_id, product_id, tier_id, next_product_id, status, original_purchase_date,
  period_start, period_end, will_renew, environment, app_account_token, last_notification_at, provider`;

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export const subFromRow = (r: any): Subscription => ({
  id: r.id,
  accountId: r.account_id,
  originalTransactionId: r.original_transaction_id,
  productId: r.product_id,
  tierId: r.tier_id,
  nextProductId: r.next_product_id,
  status: r.status,
  originalPurchaseDate: r.original_purchase_date,
  periodStart: r.period_start,
  periodEnd: r.period_end,
  willRenew: r.will_renew,
  environment: r.environment,
  appAccountToken: r.app_account_token,
  lastNotificationAt: r.last_notification_at,
  provider: r.provider === "stripe" ? "stripe" : "apple",
});

/**
 * How long past its period end a paid, still-renewing subscription keeps access (hours). A renewal notice (Apple's DID_RENEW, Stripe's
 * subscription.updated) can arrive after the old period ended (a retry, our outage): without this a paying customer gets `no_plan` meanwhile.
 * Only `active` + `willRenew`: a cancelled, expired, refunded or billing-retry subscription gets no extra time. Mirrored in SQL by RENEWAL_TOLERANCE_SQL.
 * The reconcile is the renewal itself: the notice, or the app's next PUT /v1/entitlements/apple, writes the new period and this stops mattering.
 */
export const RENEWAL_TOLERANCE_HOURS = 48;
export const RENEWAL_TOLERANCE_SQL = `CASE WHEN status = 'active' AND will_renew THEN interval '${RENEWAL_TOLERANCE_HOURS} hours' ELSE interval '0' END`;
const toleranceMs = (s: Subscription): number => (s.status === "active" && s.willRenew ? RENEWAL_TOLERANCE_HOURS * 3600_000 : 0);

/** Access to the plan: paid up (active) or inside Apple's grace period, and the period has not ended (a renewing one gets RENEWAL_TOLERANCE_HOURS extra). Refunds end it at once (period_end is set to the refund time). */
export const hasAccess = (s: Subscription, now: Date): boolean => (s.status === "active" || s.status === "grace") && s.periodEnd.getTime() + toleranceMs(s) > now.getTime();

/** The tier an Apple product buys, from APPLE_PRODUCT_TIERS. Undefined: the product is not ours to sell. */
export function productTierId(cfg: Pick<Config, "APPLE_PRODUCT_TIERS">, productId: string): string | undefined {
  let map: unknown;
  try {
    map = JSON.parse(cfg.APPLE_PRODUCT_TIERS);
  } catch {
    return undefined;
  }
  const v = map && typeof map === "object" ? (map as Record<string, unknown>)[productId] : undefined;
  return typeof v === "string" ? v : undefined;
}

/** Key of an Apple identity in trial_spent: a hash, so the table holds no Apple id. */
export const appleSubHash = (sub: string): string => createHash("sha256").update(`trial|${sub}`).digest("hex");

export async function loadTiers(pool: Queryable): Promise<Map<string, Tier>> {
  const { rows } = await pool.query("SELECT id, name, words_per_period, rank FROM tiers WHERE active ORDER BY rank");
  return new Map(rows.map((r) => [r.id as string, { id: r.id, name: r.name, wordsPerPeriod: Number(r.words_per_period), rank: r.rank }]));
}

export const tierView = (t: Tier | null) => (t ? { id: t.id, name: t.name, wordsPerPeriod: t.wordsPerPeriod } : null);

export interface Standing {
  mode: "plan" | "trial";
  /** The tier being used: the subscription's, or null on the trial. */
  tier: Tier | null;
  /** The best live subscription, else the most recent one (shown by /v1/me even when it has lapsed). */
  subscription: Subscription | null;
  /** Words the person may use in this window: the tier's per period, or the trial's, once. */
  limitWords: number;
  /** Words already counted in this window (the plan's period, or all trial words, ever). */
  usedWords: number;
  /** Estimates of this account's jobs still in flight (other than `excludeJobId`). */
  reservedWords: number;
  periodStart: Date | null;
  periodEnd: Date | null;
  /** Null on a plan. */
  trialWordsLeft: number | null;
  /** Bought extra hours, in words, not yet used (already inside `limitWords`). Only on a card or store plan; carries over between periods. */
  topupWords?: number;
  /** Set when an organization's contract pays for this account: the pool is shared, `usedWords` counts every member. */
  organization?: { id: string; name: string; contractEnd: Date | null };
}

/** The tier tag for accounts billed outside the stores (see ENTERPRISE_EMAIL_DOMAINS). */
export const ENTERPRISE_TIER_ID = "enterprise";

/** Whether this address belongs to an Enterprise domain (exact domain, case-insensitive; not a lookalike suffix). */
export function isEnterpriseEmail(cfg: Pick<Config, "ENTERPRISE_EMAIL_DOMAINS">, email: string | null | undefined): boolean {
  const at = email ? email.lastIndexOf("@") : -1;
  if (at < 0) return false;
  const domain = email!.slice(at + 1).trim().toLowerCase();
  return cfg.ENTERPRISE_EMAIL_DOMAINS.split(",").some((d) => d.trim().toLowerCase() === domain && domain !== "");
}

/** The organization whose live contract covers this email's domain, if any. */
export async function organizationFor(pool: Queryable, email: string | null | undefined, now: Date): Promise<{ id: string; name: string; poolWords: number; contractEnd: Date | null } | null> {
  const at = email ? email.lastIndexOf("@") : -1;
  if (at < 0) return null;
  const { rows } = await pool.query(
    `SELECT o.id, o.name, o.pool_words, o.contract_end FROM organization_domains d JOIN organizations o ON o.id = d.org_id
     WHERE d.domain = $1 AND o.status = 'active' AND o.contract_start <= $2 AND (o.contract_end IS NULL OR o.contract_end > $2)`,
    [email!.slice(at + 1).trim().toLowerCase(), now],
  );
  const r = rows[0];
  return r ? { id: r.id, name: r.name, poolWords: Number(r.pool_words), contractEnd: r.contract_end } : null;
}

/**
 * Jobs that hold a reservation: in flight, or `receiving` (the words are reserved before the upload is accepted, see usage.reserveJob;
 * a receiving row older than an hour is an upload that died with its server and holds nothing).
 */
const HOLDING = "(status IN ('queued','transcribing','writing') OR (status = 'receiving' AND created_at > now() - interval '1 hour'))";
const RESERVED_SQL = `SELECT COALESCE(sum(reserved_words),0)::bigint AS n FROM jobs WHERE account_id = ANY($1::uuid[]) AND ${HOLDING} AND ($2::uuid IS NULL OR id <> $2)`;

/** Words that count against an account right now: this is the one place the rule lives. */
export async function standing(pool: Queryable, cfg: Config, accountId: string, now = new Date(), excludeJobId?: string): Promise<Standing> {
  const tiers = await loadTiers(pool);
  const enterprise = tiers.get(ENTERPRISE_TIER_ID);
  if (enterprise) {
    const who = await pool.query("SELECT email FROM accounts WHERE id = $1", [accountId]);
    const email: string | null = who.rows[0]?.email ?? null;
    // A calendar month in UTC; every word counts (trial or not). A database contract wins over the env list.
    const start = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), 1));
    const end = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() + 1, 1));
    const org = await organizationFor(pool, email, now);
    if (org) {
      // One pool for the whole organization: sum over every account on its domains.
      const domains = (await pool.query("SELECT domain FROM organization_domains WHERE org_id = $1", [org.id])).rows.map((r) => r.domain as string);
      const members = (await pool.query("SELECT id FROM accounts WHERE lower(split_part(email,'@',2)) = ANY($1::text[])", [domains])).rows.map((r) => r.id as string);
      const ids = members.includes(accountId) ? members : [...members, accountId];
      const used = await pool.query("SELECT COALESCE(sum(words),0)::bigint AS n FROM usage_words WHERE account_id = ANY($1::uuid[]) AND counted_at >= $2 AND counted_at < $3", [ids, start, end]);
      const reserved = await pool.query(RESERVED_SQL, [ids, excludeJobId ?? null]);
      return {
        mode: "plan", tier: { ...enterprise, wordsPerPeriod: org.poolWords }, subscription: null, limitWords: org.poolWords, usedWords: Number(used.rows[0].n),
        reservedWords: Number(reserved.rows[0].n), periodStart: start, periodEnd: end, trialWordsLeft: null,
        organization: { id: org.id, name: org.name, contractEnd: org.contractEnd },
      };
    }
    if (isEnterpriseEmail(cfg, email)) {
      const used = await pool.query("SELECT COALESCE(sum(words),0)::bigint AS n FROM usage_words WHERE account_id = $1 AND counted_at >= $2 AND counted_at < $3", [accountId, start, end]);
      const reserved = await pool.query(RESERVED_SQL, [[accountId], excludeJobId ?? null]);
      return { mode: "plan", tier: enterprise, subscription: null, limitWords: enterprise.wordsPerPeriod, usedWords: Number(used.rows[0].n), reservedWords: Number(reserved.rows[0].n), periodStart: start, periodEnd: end, trialWordsLeft: null };
    }
  }
  const { rows } = await pool.query(`SELECT ${SUB_COLUMNS} FROM subscriptions WHERE account_id = $1`, [accountId]);
  const subs = rows.map(subFromRow);
  const live = subs
    .filter((s) => hasAccess(s, now) && s.tierId && tiers.has(s.tierId))
    .sort((a, b) => tiers.get(b.tierId!)!.rank - tiers.get(a.tierId!)!.rank || b.periodEnd.getTime() - a.periodEnd.getTime());
  const reservedQ = await pool.query(
    `SELECT COALESCE(sum(reserved_words),0)::bigint AS n FROM jobs WHERE account_id = $1 AND ${HOLDING} AND ($2::uuid IS NULL OR id <> $2)`,
    [accountId, excludeJobId ?? null],
  );
  const reservedWords = Number(reservedQ.rows[0].n);

  if (live[0]) {
    const sub = live[0];
    const tier = tiers.get(sub.tierId!)!;
    // The window follows the BILLING period (period_start = the current paid period's start), not the first purchase: Apple keeps the original
    // transaction when someone lapses and returns, and the allowance must restart on the day they pay again. While a late renewal is awaited
    // (now past period_end, inside the tolerance) the window stays the last one instead of rolling over to a fresh allowance.
    const at = now < sub.periodEnd ? now : new Date(Math.max(sub.periodStart.getTime(), sub.periodEnd.getTime() - 1));
    const win = periodFor(sub.periodStart, at);
    // Words taken from the top-up balance do not count against the plan's own allowance: they are paid for twice otherwise.
    const u = await pool.query("SELECT COALESCE(sum(words - from_topup),0)::bigint AS n FROM usage_words WHERE account_id = $1 AND NOT on_trial AND counted_at >= $2 AND counted_at < $3", [accountId, win.start, win.end]);
    const bal = await pool.query(
      "SELECT (SELECT COALESCE(sum(CASE WHEN refunded_at IS NULL THEN words ELSE absorbed_words END),0) FROM topups WHERE account_id = $1) - (SELECT COALESCE(sum(from_topup),0) FROM usage_words WHERE account_id = $1) AS n",
      [accountId],
    );
    const topupWords = Math.max(0, Number(bal.rows[0].n));
    return { mode: "plan", tier, subscription: sub, limitWords: tier.wordsPerPeriod + topupWords, usedWords: Number(u.rows[0].n), reservedWords, periodStart: win.start, periodEnd: win.end, trialWordsLeft: null, topupWords };
  }
  // The trial: the `trial` tier's words (27,000, 3 hours), once per Sign in with Apple account. An account with no Apple identity (email code, Google)
  // gets none, otherwise it can be farmed with throwaway addresses. TRIAL_WORDS set is an operator override (testers, or 0 for no trial) and applies to everyone.
  const who = await pool.query("SELECT apple_sub FROM accounts WHERE id = $1", [accountId]);
  const appleSub: string | null = who.rows[0]?.apple_sub ?? null;
  const trialLimit = cfg.TRIAL_WORDS ?? (appleSub ? (tiers.get("trial")?.wordsPerPeriod ?? 0) : 0);
  const u = await pool.query("SELECT COALESCE(sum(words),0)::bigint AS n FROM usage_words WHERE account_id = $1 AND on_trial", [accountId]);
  const spent = appleSub ? await pool.query("SELECT words FROM trial_spent WHERE apple_sub_hash = $1", [appleSubHash(appleSub)]) : null;
  const used = Number(u.rows[0].n) + Number(spent?.rows[0]?.words ?? 0);
  const last = subs.sort((a, b) => b.periodEnd.getTime() - a.periodEnd.getTime())[0] ?? null;
  return { mode: "trial", tier: null, subscription: last, limitWords: trialLimit, usedWords: used, reservedWords, periodStart: null, periodEnd: null, trialWordsLeft: Math.max(0, trialLimit - used) };
}

/**
 * Takes refunded top-up packs off the balance, once. `by` picks the pack: its own id (Apple) or the Stripe payment behind it (card).
 * Hours already used are not taken back: if the pack was partly spent, the spent part would otherwise stay subtracted and eat into
 * the NEXT pack the customer buys. So the shortfall (what the refund removes beyond what was left) is written on the refunded row
 * as absorbed_words, and the balance counts it back. Nothing is charged for it. Returns how many packs were marked.
 */
export async function refundTopups(client: { query: Pool["query"] }, by: "id" | "payment_intent", value: string): Promise<number> {
  const packs = await client.query(`SELECT id, account_id, words FROM topups WHERE ${by} = $1 AND refunded_at IS NULL ORDER BY created_at, id FOR UPDATE`, [value]);
  for (const p of packs.rows) {
    const bal = await client.query(
      "SELECT (SELECT COALESCE(sum(CASE WHEN refunded_at IS NULL THEN words ELSE absorbed_words END),0) FROM topups WHERE account_id = $1) - (SELECT COALESCE(sum(from_topup),0) FROM usage_words WHERE account_id = $1) AS n",
      [p.account_id],
    );
    const words = Number(p.words);
    const absorbed = Math.min(words, Math.max(0, words - Number(bal.rows[0].n)));
    await client.query("UPDATE topups SET refunded_at = now(), absorbed_words = $2 WHERE id = $1", [p.id, absorbed]);
  }
  return packs.rows.length;
}

export type SubmitDecision =
  | { ok: true }
  | { ok: false; status: 402; code: "no_plan" | "quota_exceeded"; error: string; tier?: string; resetsAt?: string };

/**
 * Pure rule for the submit check and the worker's re-check. A job is refused when its estimate does not fit in what is
 * left (limit - used - reservations of jobs in flight). A job that was admitted may still overshoot by its own size once
 * its real count is known: it is never failed for that, the NEXT one is refused.
 */
export function decide(st: Pick<Standing, "mode" | "tier" | "limitWords" | "usedWords" | "reservedWords" | "periodEnd">, wantWords: number): SubmitDecision {
  const left = st.limitWords - st.usedWords - st.reservedWords;
  if (wantWords <= left) return { ok: true };
  if (st.mode === "trial") {
    // No free allowance at all (TRIAL_WORDS=0): Cloud is for paid plans only, so there was never a trial to use up.
    if (st.limitWords <= 0) return { ok: false, status: 402, code: "no_plan", error: "Skjald Cloud needs a paid plan. Subscribe to continue." };
    // Nothing left of the trial and nothing running: there is no plan to continue on.
    if (st.limitWords - st.usedWords <= 0) return { ok: false, status: 402, code: "no_plan", error: "The free trial is used up. Subscribe to Skjald Cloud to continue." };
    return { ok: false, status: 402, code: "quota_exceeded", error: "This recording is longer than the words you have left in the trial" };
  }
  return {
    ok: false,
    status: 402,
    code: "quota_exceeded",
    error: "This recording is longer than the words you have left this period",
    tier: st.tier?.id,
    resetsAt: st.periodEnd?.toISOString(),
  };
}
