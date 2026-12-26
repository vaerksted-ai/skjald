import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import type { VerifiedNotification, VerifiedTransaction } from "./entitlements.js";
import { log } from "./log.js";
import { hasAccess, productTierId, refundTopups, SUB_COLUMNS, subFromRow, type SubStatus, type Subscription } from "./tiers.js";

type Db = { query: Pool["query"] };

/** A non-expiring product (never sold today) has no period end: far in the future. */
const FOREVER = new Date("9999-01-01T00:00:00Z");
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** Serialises everything that touches one Apple subscription (a notification and a bind can race). Released at COMMIT. */
const lock = (db: Db, originalTransactionId: string) => db.query("SELECT pg_advisory_xact_lock(hashtext($1))", [`sub:${originalTransactionId}`]);

async function existing(db: Db, originalTransactionId: string): Promise<Subscription | null> {
  const { rows } = await db.query(`SELECT ${SUB_COLUMNS} FROM subscriptions WHERE original_transaction_id = $1`, [originalTransactionId]);
  return rows[0] ? subFromRow(rows[0]) : null;
}

export async function accountIdByToken(db: Db, token: string | null | undefined): Promise<string | null> {
  if (!token || !UUID.test(token)) return null;
  const { rows } = await db.query("SELECT id FROM accounts WHERE app_account_token = $1", [token.toLowerCase()]);
  return rows[0]?.id ?? null;
}

interface Fields {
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
}

/** Inserts, or updates keeping an account already bound (never moves a subscription to another account). Returns false when another account owns it. */
async function upsert(db: Db, f: Fields): Promise<boolean> {
  const { rowCount } = await db.query(
    `INSERT INTO subscriptions (account_id, original_transaction_id, product_id, tier_id, next_product_id, status, original_purchase_date,
        period_start, period_end, will_renew, environment, app_account_token, last_notification_at)
     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
     ON CONFLICT (original_transaction_id) DO UPDATE SET
       account_id = COALESCE(subscriptions.account_id, EXCLUDED.account_id), product_id = EXCLUDED.product_id, tier_id = EXCLUDED.tier_id,
       next_product_id = EXCLUDED.next_product_id, status = EXCLUDED.status, original_purchase_date = EXCLUDED.original_purchase_date,
       period_start = EXCLUDED.period_start, period_end = EXCLUDED.period_end, will_renew = EXCLUDED.will_renew, environment = EXCLUDED.environment,
       app_account_token = COALESCE(EXCLUDED.app_account_token, subscriptions.app_account_token),
       last_notification_at = COALESCE(EXCLUDED.last_notification_at, subscriptions.last_notification_at), updated_at = now()
     WHERE subscriptions.account_id IS NULL OR EXCLUDED.account_id IS NULL OR subscriptions.account_id = EXCLUDED.account_id`,
    [f.accountId, f.originalTransactionId, f.productId, f.tierId, f.nextProductId, f.status, f.originalPurchaseDate, f.periodStart, f.periodEnd, f.willRenew, f.environment.toLowerCase(), f.appAccountToken, f.lastNotificationAt],
  );
  return (rowCount ?? 0) > 0;
}

const txEnd = (tx: VerifiedTransaction) => tx.expiresAt ?? FOREVER;

export type BindResult =
  | { ok: true; subscription: Subscription }
  | { ok: false; reason: "bound_elsewhere" | "token_mismatch" };

/** Another subscription of this account that currently gives access (either provider), other than `exceptOriginalTransactionId`. */
export async function otherLiveSubscription(db: Db, accountId: string, exceptOriginalTransactionId: string | null, now: Date): Promise<Subscription | null> {
  const { rows } = await db.query(`SELECT ${SUB_COLUMNS} FROM subscriptions WHERE account_id = $1 AND original_transaction_id <> $2`, [accountId, exceptOriginalTransactionId ?? ""]);
  return rows.map(subFromRow).find((s) => hasAccess(s, now)) ?? null;
}

/**
 * PUT /v1/entitlements/apple: binds a verified transaction to the signed-in account (the product was already checked).
 * A subscription already known from notifications keeps the state they gave it (grace, refund) unless the transaction is a newer period.
 */
export async function bindTransaction(pool: Pool, cfg: Config, accountId: string, tx: VerifiedTransaction, now = new Date()): Promise<BindResult> {
  const client = await pool.connect();
  try {
    await client.query("BEGIN");
    await lock(client, tx.originalTransactionId);
    const own = await client.query("SELECT app_account_token FROM accounts WHERE id = $1", [accountId]);
    const myToken: string | undefined = own.rows[0]?.app_account_token;
    if (tx.appAccountToken && tx.appAccountToken.toLowerCase() !== myToken?.toLowerCase()) {
      await client.query("ROLLBACK");
      return { ok: false, reason: "token_mismatch" };
    }
    const cur = await existing(client, tx.originalTransactionId);
    if (cur?.accountId && cur.accountId !== accountId) {
      await client.query("ROLLBACK");
      return { ok: false, reason: "bound_elsewhere" };
    }
    // One paid plan at a time is enforced BEFORE payment (Stripe checkout answers 409). Here the person has already been charged by StoreKit,
    // so the transaction is bound anyway: refusing would leave someone who paid with nothing. The account's effective plan is the highest-ranked
    // live subscription (tiers.standing), never the sum of both, and the double payment is logged for support (a refund is the remedy).
    if (!tx.revoked && txEnd(tx) > now) {
      const other = await otherLiveSubscription(client, accountId, tx.originalTransactionId, now);
      if (other) log("warn", "double_subscription", { accountId, subscription: tx.originalTransactionId, provider: "apple", otherSubscription: other.originalTransactionId, otherProvider: other.provider, via: "bind" });
    }
    const fresh: Pick<Fields, "status" | "periodStart" | "periodEnd" | "productId" | "willRenew" | "nextProductId"> = {
      status: tx.revoked ? "revoked" : txEnd(tx) > now ? "active" : "expired",
      periodStart: tx.purchaseDate ?? tx.originalPurchaseDate,
      periodEnd: tx.revoked ? now : txEnd(tx),
      productId: tx.productId,
      willRenew: cur?.willRenew ?? true,
      nextProductId: cur?.nextProductId ?? null,
    };
    // Keep what a notification said unless this transaction is a later period or a revocation.
    // A refund or revoke is final here: an older copy of the transaction on a device must not bring the plan back (a re-subscription arrives as SUBSCRIBED).
    const keep = !!cur && !tx.revoked && (cur.status === "revoked" || (cur.periodEnd >= txEnd(tx) && cur.status !== "expired"));
    const f: Fields = {
      accountId,
      originalTransactionId: tx.originalTransactionId,
      tierId: productTierId(cfg, keep ? cur!.productId : tx.productId) ?? null,
      originalPurchaseDate: tx.originalPurchaseDate,
      environment: tx.environment,
      appAccountToken: tx.appAccountToken ?? null,
      lastNotificationAt: null,
      ...(keep ? { status: cur!.status, periodStart: cur!.periodStart, periodEnd: cur!.periodEnd, productId: cur!.productId, willRenew: cur!.willRenew, nextProductId: cur!.nextProductId } : fresh),
    };
    if (!(await upsert(client, f))) {
      await client.query("ROLLBACK");
      return { ok: false, reason: "bound_elsewhere" };
    }
    const sub = (await existing(client, tx.originalTransactionId))!;
    await client.query("COMMIT");
    return { ok: true, subscription: sub };
  } catch (e) {
    await client.query("ROLLBACK").catch(() => {});
    throw e;
  } finally {
    client.release();
  }
}

export type NotificationOutcome = "applied" | "duplicate" | "stale" | "ignored";

/** Notification types that only say "look at the transaction again" (a new period, an extension). */
const REFRESH = new Set(["SUBSCRIBED", "DID_RENEW", "RENEWAL_EXTENDED", "OFFER_REDEEMED"]);

/**
 * Applies one verified notification, idempotently by notificationUUID and in one transaction (a failure leaves no trace, so Apple's
 * retry is applied normally). Throws only for a database error: the route answers 500 then and Apple retries.
 */
export async function applyNotification(pool: Pool, cfg: Config, n: VerifiedNotification, payloadHash: string, now = new Date()): Promise<NotificationOutcome> {
  const client = await pool.connect();
  try {
    await client.query("BEGIN");
    const ins = await client.query("INSERT INTO apple_notifications (notification_uuid, type, subtype, payload_hash) VALUES ($1,$2,$3,$4) ON CONFLICT (notification_uuid) DO NOTHING", [n.notificationUUID, n.type, n.subtype, payloadHash]);
    if (!ins.rowCount) {
      await client.query("ROLLBACK");
      return "duplicate";
    }
    const tx = n.transaction;
    if (!tx) {
      await client.query("COMMIT"); // e.g. TEST, or a type that carries no transaction: recorded, nothing to do
      log("info", "apple_notification_ignored", { type: n.type, subtype: n.subtype });
      return "ignored";
    }
    if (tx.productId === cfg.APPLE_TOPUP_PRODUCT_ID) {
      // The top-up consumable is no subscription: it never becomes a subscriptions row. A refund (or revoke) takes its hours off the balance.
      // The purchase may not have reached us yet: then there is no row to mark, and the app's later registration is refused as revoked.
      if ((n.type === "REFUND" || n.type === "REVOKE") && tx.transactionId) {
        const removed = await refundTopups(client, "id", `apple:${tx.transactionId}`);
        await client.query("COMMIT");
        log("info", "apple_notification_topup_refund", { type: n.type, removed });
        return removed > 0 ? "applied" : "ignored";
      }
      await client.query("COMMIT");
      log("info", "apple_notification_topup_ignored", { type: n.type, subtype: n.subtype });
      return "ignored";
    }
    await lock(client, tx.originalTransactionId);
    const cur = await existing(client, tx.originalTransactionId);
    if (cur?.lastNotificationAt && n.signedDate < cur.lastNotificationAt) {
      await client.query("COMMIT"); // Apple delivers out of order: an older one must not undo a newer one
      log("info", "apple_notification_stale", { type: n.type });
      return "stale";
    }
    const known = REFRESH.has(n.type) || ["DID_CHANGE_RENEWAL_STATUS", "DID_CHANGE_RENEWAL_PREF", "DID_FAIL_TO_RENEW", "GRACE_PERIOD_EXPIRED", "EXPIRED", "REFUND", "REVOKE"].includes(n.type);
    if (!known) {
      await client.query("COMMIT");
      log("info", "apple_notification_unhandled", { type: n.type, subtype: n.subtype });
      return "ignored";
    }

    const accountId = cur?.accountId ?? (await accountIdByToken(client, tx.appAccountToken));
    const tierId = productTierId(cfg, tx.productId) ?? null;
    if (!tierId) log("warn", "apple_product_unmapped", { productId: tx.productId });
    const renewal = n.renewal;
    // The state the transaction itself describes (used when there is no row yet, and on a new period).
    let status: SubStatus = tx.revoked ? "revoked" : "active";
    let periodStart = tx.purchaseDate ?? tx.originalPurchaseDate;
    let periodEnd = tx.revoked ? now : txEnd(tx);
    let willRenew = renewal?.willRenew ?? cur?.willRenew ?? true;
    const productId = tx.productId;
    let nextProduct = renewal?.autoRenewProductId ?? cur?.nextProductId ?? null;
    if (nextProduct === productId) nextProduct = null;

    switch (n.type) {
      case "DID_CHANGE_RENEWAL_STATUS":
        if (n.subtype === "AUTO_RENEW_DISABLED") willRenew = false;
        else if (n.subtype === "AUTO_RENEW_ENABLED") willRenew = true;
        if (cur) ({ status, periodStart, periodEnd } = cur); // only the renewal flag changes
        break;
      case "DID_CHANGE_RENEWAL_PREF":
        // An upgrade arrives with the new product in the transaction (effective now); a downgrade only sets the next product (effective at renewal).
        if (cur) ({ status, periodStart, periodEnd } = cur);
        break;
      case "DID_FAIL_TO_RENEW":
        if (n.subtype === "GRACE_PERIOD") {
          status = "grace";
          periodEnd = renewal?.gracePeriodExpiresDate ?? txEnd(tx);
        } else {
          status = "billing_retry";
          periodEnd = txEnd(tx);
        }
        periodStart = cur?.periodStart ?? periodStart;
        break;
      case "GRACE_PERIOD_EXPIRED":
        status = "billing_retry";
        periodEnd = new Date(Math.min((cur?.periodEnd ?? txEnd(tx)).getTime(), n.signedDate.getTime()));
        periodStart = cur?.periodStart ?? periodStart;
        break;
      case "EXPIRED":
        status = "expired";
        willRenew = false;
        periodEnd = txEnd(tx);
        break;
      case "REFUND":
      case "REVOKE":
        status = "revoked";
        willRenew = false;
        periodEnd = new Date(Math.min((cur?.periodEnd ?? now).getTime(), now.getTime()));
        break;
      default: // SUBSCRIBED, DID_RENEW, RENEWAL_EXTENDED, OFFER_REDEEMED
        if (!tx.revoked) status = "active";
    }

    const ok = await upsert(client, {
      accountId,
      originalTransactionId: tx.originalTransactionId,
      productId,
      tierId,
      nextProductId: nextProduct,
      status,
      originalPurchaseDate: tx.originalPurchaseDate,
      periodStart,
      periodEnd,
      willRenew,
      environment: tx.environment,
      appAccountToken: tx.appAccountToken ?? null,
      lastNotificationAt: n.signedDate,
    });
    if (!ok) log("warn", "apple_notification_owner_conflict", { type: n.type });
    else if (accountId && status === "active") {
      const other = await otherLiveSubscription(client, accountId, tx.originalTransactionId, now);
      if (other) log("warn", "double_subscription", { accountId, subscription: tx.originalTransactionId, provider: "apple", otherSubscription: other.originalTransactionId, otherProvider: other.provider, via: "notification" });
    }
    await client.query("COMMIT");
    return "applied";
  } catch (e) {
    await client.query("ROLLBACK").catch(() => {});
    throw e;
  } finally {
    client.release();
  }
}
