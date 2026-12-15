import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import type { VerifiedTransaction } from "./entitlements.js";
import { wordsPerTopupHour } from "./stripe.js";

/** One App Store top-up purchase is a pack of this many hours (60 kr), the same pack the card sells. */
export const APPLE_TOPUP_HOURS = 10;

export type AppleTopupResult =
  | { ok: true; credited: boolean; hours: number }
  | { ok: false; reason: "not_a_topup" | "revoked" | "token_mismatch" | "bound_elsewhere" };

/**
 * PUT /v1/topups/apple: puts a verified consumable purchase on the account's top-up balance. Idempotent by the purchase's own
 * transaction id (the app may send it again after a lost answer, and Apple keeps handing out an unfinished purchase until the app
 * finishes it). The purchase must carry this account's app account token: a signed purchase is not a bearer cheque, so another
 * signed-in account cannot claim it.
 */
export async function recordAppleTopup(pool: Pool, cfg: Config, accountId: string, tx: VerifiedTransaction): Promise<AppleTopupResult> {
  if (tx.bundleId !== cfg.APPLE_BUNDLE_ID || tx.productId !== cfg.APPLE_TOPUP_PRODUCT_ID || !tx.transactionId) return { ok: false, reason: "not_a_topup" };
  if (tx.revoked) return { ok: false, reason: "revoked" };
  const own = await pool.query("SELECT app_account_token FROM accounts WHERE id = $1", [accountId]);
  const myToken: string | undefined = own.rows[0]?.app_account_token;
  if (!tx.appAccountToken || tx.appAccountToken.toLowerCase() !== myToken?.toLowerCase()) return { ok: false, reason: "token_mismatch" };
  const id = `apple:${tx.transactionId}`;
  const ins = await pool.query(
    "INSERT INTO topups (id, account_id, hours, words) VALUES ($1,$2,$3,$4) ON CONFLICT (id) DO NOTHING",
    [id, accountId, APPLE_TOPUP_HOURS, APPLE_TOPUP_HOURS * wordsPerTopupHour(cfg)],
  );
  if ((ins.rowCount ?? 0) > 0) return { ok: true, credited: true, hours: APPLE_TOPUP_HOURS };
  const row = await pool.query("SELECT account_id, hours FROM topups WHERE id = $1", [id]);
  if (row.rows[0]?.account_id !== accountId) return { ok: false, reason: "bound_elsewhere" };
  return { ok: true, credited: false, hours: Number(row.rows[0].hours) };
}
