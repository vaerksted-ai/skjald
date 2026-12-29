import { createHmac, timingSafeEqual } from "node:crypto";
import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import { log } from "./log.js";
import { otherLiveSubscription } from "./subscriptions.js";
import { refundTopups, type SubStatus } from "./tiers.js";

/**
 * Stripe is how a Mac (or any install outside the App Store) buys a plan. The App Store sells the same tiers; both write
 * `subscriptions` rows, so the quota, `/v1/me` and the plan check have one code path (see migration 202).
 *
 * No Stripe SDK: the calls are three form-encoded POSTs and one signature check, small enough to read and to test.
 */

const API = "https://api.stripe.com";

/** Stripe signs the raw body: `Stripe-Signature: t=<unix>,v1=<hmac sha256 of "<t>.<body>">[,v1=...]`. */
export function verifySignature(rawBody: string, header: string | undefined, secret: string, nowMs: number, toleranceSeconds = 300): boolean {
  if (!header) return false;
  const parts = header.split(",").map((p) => p.trim().split("="));
  const t = parts.find(([k]) => k === "t")?.[1];
  const signatures = parts.filter(([k]) => k === "v1").map(([, v]) => v ?? "");
  const ts = Number(t);
  if (!t || !Number.isFinite(ts) || signatures.length === 0) return false;
  if (Math.abs(nowMs / 1000 - ts) > toleranceSeconds) return false;
  const expected = createHmac("sha256", secret).update(`${t}.${rawBody}`).digest();
  return signatures.some((s) => {
    const given = Buffer.from(s, "hex");
    return given.length === expected.length && timingSafeEqual(given, expected);
  });
}

/** Stripe's subscription status as ours. null: not a subscription anyone has paid for yet (nothing to record). */
export function mapStatus(status: string): SubStatus | null {
  switch (status) {
    case "active":
    case "trialing":
      return "active";
    // The card failed and Stripe is retrying: access continues, as in Apple's billing grace period.
    case "past_due":
      return "grace";
    case "unpaid":
    case "canceled":
    case "incomplete_expired":
    case "paused":
      return "expired";
    default:
      return null; // incomplete: the first payment has not gone through
  }
}

/** The part of a Stripe subscription object we read. Both the old (`current_period_*` on the subscription) and the new (on the item) shapes. */
export interface StripeSubscription {
  id: string;
  customer: string;
  status: string;
  cancel_at_period_end?: boolean;
  start_date?: number;
  current_period_start?: number;
  current_period_end?: number;
  livemode?: boolean;
  metadata?: Record<string, string>;
  items?: { data?: Array<{ current_period_start?: number; current_period_end?: number; price?: { lookup_key?: string | null } }> };
}

export interface SubscriptionFields {
  originalTransactionId: string;
  productId: string;
  tierId: string;
  status: SubStatus;
  originalPurchaseDate: Date;
  periodStart: Date;
  periodEnd: Date;
  willRenew: boolean;
  environment: "production" | "sandbox";
}

export function priceTiers(cfg: Pick<Config, "STRIPE_PRICE_TIERS">): Record<string, string> {
  try {
    const v = JSON.parse(cfg.STRIPE_PRICE_TIERS);
    return v && typeof v === "object" ? (v as Record<string, string>) : {};
  } catch {
    return {};
  }
}

/** What to store for a subscription, or null when it is not ours (another product on this Stripe account) or not paid yet. */
export function toFields(sub: StripeSubscription, tiers: Record<string, string>): SubscriptionFields | null {
  const item = sub.items?.data?.[0];
  const lookupKey = item?.price?.lookup_key ?? undefined;
  const tierId = lookupKey ? tiers[lookupKey] : undefined;
  if (!lookupKey || !tierId) return null;
  const status = mapStatus(sub.status);
  if (!status) return null;
  const start = item?.current_period_start ?? sub.current_period_start;
  const end = item?.current_period_end ?? sub.current_period_end;
  if (!start || !end) return null;
  return {
    originalTransactionId: `stripe:${sub.id}`,
    productId: lookupKey,
    tierId,
    status,
    originalPurchaseDate: new Date((sub.start_date ?? start) * 1000),
    periodStart: new Date(start * 1000),
    periodEnd: new Date(end * 1000),
    willRenew: !sub.cancel_at_period_end && status !== "expired",
    environment: sub.livemode === false ? "sandbox" : "production",
  };
}

export interface StripeEvent {
  id: string;
  type: string;
  created: number;
  data: { object: Record<string, unknown> };
}

/** The part of a Checkout Session we read. A top-up is one we made ourselves: `metadata.kind` says so, `metadata.hours` is what was bought. */
export interface StripeCheckoutSession {
  id: string;
  mode?: string;
  payment_status?: string;
  customer?: string | null;
  client_reference_id?: string | null;
  payment_intent?: string | null;
  amount_total?: number | null;
  currency?: string | null;
  metadata?: Record<string, string>;
  consent?: { terms_of_service?: string | null } | null;
}

export const TOPUP_KIND = "cloud_topup";

/** The version of the consent text below. Stored on the checkout session so a later change to the words can be told apart from this one. */
export const CONSENT_VERSION = "withdrawal-2026-12";

/**
 * The checkbox at checkout (EU consumer rule for digital services that start at once): the buyer asks us to start now and accepts losing the
 * right of withdrawal once the service has been fully provided. Stripe keeps the answer on the session (`consent.terms_of_service`), and
 * the checkout cannot be paid without ticking it. Needs the terms URL set in the Stripe Dashboard too.
 */
export function consentFields(termsUrl: string): Record<string, string> {
  return {
    "consent_collection[terms_of_service]": "required",
    "custom_text[terms_of_service_acceptance][message]": `I have read the [terms](${termsUrl}). I ask Skjald to start the service now, and I understand that I lose my right of withdrawal once the service has been fully provided.`,
    "metadata[consent_version]": CONSENT_VERSION,
  };
}

/** Words one top-up hour buys: the server's own rate, so an hour here is an hour of audio in the quota. */
export const wordsPerTopupHour = (cfg: Pick<Config, "WORDS_PER_AUDIO_MINUTE">): number => Math.round(cfg.WORDS_PER_AUDIO_MINUTE * 60);

/** A paid top-up checkout becomes a balance row. Anything else (a subscription checkout, another product, an unpaid session) is not ours to record. */
async function recordTopup(client: { query: Pool["query"] }, cfg: Config, session: StripeCheckoutSession): Promise<"ignored" | "no_account" | "topup"> {
  if (session.mode !== "payment" || session.metadata?.kind !== TOPUP_KIND || session.payment_status !== "paid") return "ignored";
  const hours = Number(session.metadata.hours);
  if (!Number.isInteger(hours) || hours < 1) return "ignored";
  let accountId: string | null = null;
  const ref = session.metadata.account_id ?? session.client_reference_id;
  if (ref) {
    const r = await client.query("SELECT id FROM accounts WHERE id = $1", [ref]).catch(() => ({ rows: [] as { id: string }[] }));
    accountId = r.rows[0]?.id ?? null;
  }
  if (!accountId && session.customer) {
    const r = await client.query("SELECT id FROM accounts WHERE stripe_customer_id = $1", [session.customer]);
    accountId = r.rows[0]?.id ?? null;
  }
  if (!accountId) return "no_account";
  // The completed event and the delayed-payment event can both arrive for one session: the session id keeps it to one balance row.
  await client.query(
    "INSERT INTO topups (id, account_id, hours, words, amount, currency, payment_intent) VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT (id) DO NOTHING",
    [session.id, accountId, hours, hours * wordsPerTopupHour(cfg), session.amount_total ?? null, session.currency ?? null, session.payment_intent ?? null],
  );
  return "topup";
}

/** The part of a Charge we read for a refund or a dispute. */
export interface StripeCharge {
  id: string;
  payment_intent?: string | null;
  customer?: string | null;
  /** Unix seconds. */
  created?: number;
  refunded?: boolean;
}

/** The part of a Dispute we read. A dispute names its charge, not its customer. */
export interface StripeDispute {
  id: string;
  charge?: string | null;
  payment_intent?: string | null;
}

/** What applyEvent needs of the Stripe client when a refund or a dispute must stop a subscription that keeps billing. */
export type StripeSubscriptionCanceller = Pick<StripeClient, "cancelSubscription" | "getCharge">;

/**
 * A fully refunded card payment takes its top-up hours off the balance. A partial refund is left alone (the customer keeps the hours
 * and a person decides), and a refund of anything that is not a top-up changes nothing.
 */
async function refundTopup(client: { query: Pool["query"] }, charge: StripeCharge): Promise<"ignored" | "topup_refunded" | "topup_partial_refund"> {
  if (!charge.payment_intent) return "ignored";
  if (!charge.refunded) {
    const t = await client.query("SELECT 1 FROM topups WHERE payment_intent = $1", [charge.payment_intent]);
    return (t.rowCount ?? 0) > 0 ? "topup_partial_refund" : "ignored";
  }
  return (await refundTopups(client, "payment_intent", charge.payment_intent)) > 0 ? "topup_refunded" : "ignored";
}

/** The card subscriptions that this charge paid for: the CURRENT period was charged for (charged since a day before the period began), still live. */
const ENDABLE_SQL = `SELECT s.original_transaction_id FROM subscriptions s JOIN accounts a ON a.id = s.account_id
     WHERE a.stripe_customer_id = $1 AND s.provider = 'stripe' AND s.status IN ('active','grace','billing_retry')
       AND ($2::timestamptz IS NULL OR s.period_start - interval '1 day' <= $2)`;
const chargedAt = (sec: number | undefined) => (sec ? new Date(sec * 1000) : null);

/**
 * Step 1 of ending a card subscription, run BEFORE any connection is taken: cancel at Stripe every subscription this charge paid for, so no
 * network call happens while a transaction, row lock or pool client is held. Stripe keeps billing (and its next customer.subscription.updated
 * would switch access back on) unless it is cancelled, so a failure here throws, nothing is recorded and Stripe retries the event. Already
 * cancelled (404) counts as done, which also makes a retry after a later failure harmless. A top-up's charge cancels nothing.
 * Returns the ids it cancelled; endSubscriptionAccess refuses to revoke any other.
 */
async function cancelPaidSubscriptions(pool: Pool, stripe: StripeSubscriptionCanceller | undefined, customerId: string, chargedAtSec: number | undefined, paymentIntent: string | null | undefined): Promise<Set<string>> {
  const done = new Set<string>();
  if (!stripe) return done;
  if (paymentIntent && ((await pool.query("SELECT 1 FROM topups WHERE payment_intent = $1", [paymentIntent])).rowCount ?? 0) > 0) return done;
  const { rows } = await pool.query(ENDABLE_SQL, [customerId, chargedAt(chargedAtSec)]);
  for (const r of rows) {
    const id = r.original_transaction_id as string;
    try {
      await stripe.cancelSubscription(id.replace(/^stripe:/, ""));
    } catch (e) {
      if (!(e instanceof StripeError && e.status === 404)) throw e; // already cancelled: done
    }
    done.add(id);
  }
  return done;
}

/**
 * Step 2, inside the transaction (no network): ends access to the card subscription that this charge paid for (status revoked, period_end = now,
 * like an Apple REFUND). Only the subscription whose CURRENT period the charge paid for: a refund of an old invoice must not end a plan that is
 * paid up. A live subscription that is not in `cancelled` (it appeared since step 1) is NOT revoked without being cancelled: the event throws
 * and rolls back, Stripe retries it and step 1 then cancels it.
 */
async function endSubscriptionAccess(client: { query: Pool["query"] }, stripe: StripeSubscriptionCanceller | undefined, cancelled: Set<string>, customerId: string, chargedAtSec: number | undefined, now: Date): Promise<"subscription_ended" | "ignored"> {
  const { rows } = await client.query(`${ENDABLE_SQL} FOR UPDATE OF s`, [customerId, chargedAt(chargedAtSec)]);
  for (const r of rows) {
    const id = r.original_transaction_id as string;
    if (stripe && !cancelled.has(id)) throw new Error(`stripe subscription ${id} was not cancelled before it was revoked; retry the event`);
    await client.query("UPDATE subscriptions SET status = 'revoked', will_renew = false, period_end = LEAST(period_end, $2), last_notification_at = GREATEST(COALESCE(last_notification_at, $2), $2), updated_at = now() WHERE original_transaction_id = $1", [id, now]);
    // last_notification_at moves to now: a customer.subscription.updated created before the refund but delivered after it is then stale and cannot switch the plan back on.
    if (!stripe) log("error", "stripe_subscription_not_cancelled", { id, reason: "no Stripe client; it will keep billing" });
  }
  return rows.length > 0 ? "subscription_ended" : "ignored";
}

/** Records one webhook event. Returns what happened, for the log. Safe to call twice with the same event. */
export async function applyEvent(
  pool: Pool,
  cfg: Config,
  event: StripeEvent,
  stripe?: StripeSubscriptionCanceller,
  now = new Date(),
): Promise<"duplicate" | "ignored" | "recorded" | "no_account" | "topup" | "topup_refunded" | "topup_partial_refund" | "subscription_ended" | "subscription_partial_refund"> {
  // The charge a dispute names is looked up BEFORE a connection is taken: a slow Stripe call must not hold a pool client (and the row locks) open.
  // A failure here throws before anything was recorded, so Stripe retries the event.
  let disputeCharge: StripeCharge | undefined;
  let cancelled = new Set<string>(); // Stripe subscriptions already cancelled, so the transaction below makes no network call
  if (event.type === "charge.dispute.created") {
    const d = event.data.object as unknown as StripeDispute;
    if (d.charge && stripe) disputeCharge = await stripe.getCharge(d.charge);
    if (disputeCharge?.customer) cancelled = await cancelPaidSubscriptions(pool, stripe, disputeCharge.customer, disputeCharge.created, d.payment_intent);
  } else if (event.type === "charge.refunded") {
    const c = event.data.object as unknown as StripeCharge;
    if (c.refunded && c.customer) cancelled = await cancelPaidSubscriptions(pool, stripe, c.customer, c.created, c.payment_intent);
  }
  const client = await pool.connect();
  try {
    await client.query("BEGIN");
    const seen = await client.query("INSERT INTO stripe_events (id, type) VALUES ($1, $2) ON CONFLICT (id) DO NOTHING", [event.id, event.type]);
    if ((seen.rowCount ?? 0) === 0) {
      await client.query("ROLLBACK");
      return "duplicate";
    }
    if (event.type === "checkout.session.completed" || event.type === "checkout.session.async_payment_succeeded") {
      const session = event.data.object as unknown as StripeCheckoutSession;
      // Already paid, so it cannot be refused here; a session without the consent answer is made visible for a person to look at.
      if (session.consent?.terms_of_service !== "accepted" && (session.mode === "subscription" || session.metadata?.kind === TOPUP_KIND)) {
        log("warn", "checkout_without_consent", { session: session.id, mode: session.mode });
      }
      const outcome = await recordTopup(client, cfg, session);
      await client.query("COMMIT");
      return outcome;
    }
    if (event.type === "charge.refunded") {
      const charge = event.data.object as unknown as StripeCharge;
      let outcome: Awaited<ReturnType<typeof refundTopup>> | Awaited<ReturnType<typeof endSubscriptionAccess>> | "subscription_partial_refund" = await refundTopup(client, charge);
      if (outcome === "ignored" && charge.customer) {
        // Not a top-up: maybe a subscription payment. A full refund ends access; a partial one is a person's call (logged).
        if (charge.refunded) outcome = await endSubscriptionAccess(client, stripe, cancelled, charge.customer, charge.created, now);
        else log("warn", "stripe_partial_refund", { charge: charge.id });
      }
      await client.query("COMMIT");
      return outcome;
    }
    if (event.type === "charge.dispute.created") {
      // A chargeback: the money is already taken back, so access ends at once (a won dispute does not bring it back by itself: a person re-grants).
      const d = event.data.object as unknown as StripeDispute;
      let outcome: "ignored" | "topup_refunded" | "subscription_ended" = "ignored";
      if (d.payment_intent && (await refundTopups(client, "payment_intent", d.payment_intent)) > 0) outcome = "topup_refunded";
      else if (d.charge) {
        const charge = disputeCharge;
        if (charge?.customer) outcome = await endSubscriptionAccess(client, stripe, cancelled, charge.customer, charge.created, now);
        else if (!stripe) log("error", "stripe_dispute_unresolved", { dispute: d.id, reason: "no Stripe client" });
      }
      log("warn", "stripe_dispute", { dispute: d.id, outcome });
      await client.query("COMMIT");
      return outcome;
    }
    if (!event.type.startsWith("customer.subscription.")) {
      await client.query("COMMIT");
      return "ignored";
    }
    const sub = event.data.object as unknown as StripeSubscription;
    const f = toFields(sub, priceTiers(cfg));
    if (!f) {
      await client.query("COMMIT");
      return "ignored";
    }
    // Which account: the one we put in the subscription's metadata at checkout, else the one that owns the Stripe customer.
    let accountId: string | null = null;
    const meta = sub.metadata?.account_id;
    if (meta) {
      const r = await client.query("SELECT id FROM accounts WHERE id = $1", [meta]).catch(() => ({ rows: [] as { id: string }[] }));
      accountId = r.rows[0]?.id ?? null;
    }
    if (!accountId) {
      const r = await client.query("SELECT id FROM accounts WHERE stripe_customer_id = $1", [sub.customer]);
      accountId = r.rows[0]?.id ?? null;
    }
    if (!accountId) {
      await client.query("COMMIT");
      return "no_account";
    }
    // An older event never overwrites a newer one (Stripe does not promise order): last_notification_at is the event's time.
    await client.query(
      `INSERT INTO subscriptions (account_id, original_transaction_id, product_id, tier_id, next_product_id, status, original_purchase_date,
          period_start, period_end, will_renew, environment, app_account_token, last_notification_at, provider)
       VALUES ($1,$2,$3,$4,NULL,$5,$6,$7,$8,$9,$10,NULL,$11,'stripe')
       ON CONFLICT (original_transaction_id) DO UPDATE SET
         product_id = EXCLUDED.product_id, tier_id = EXCLUDED.tier_id, status = EXCLUDED.status,
         period_start = EXCLUDED.period_start, period_end = EXCLUDED.period_end, will_renew = EXCLUDED.will_renew,
         environment = EXCLUDED.environment, last_notification_at = EXCLUDED.last_notification_at, updated_at = now()
       WHERE subscriptions.last_notification_at IS NULL OR subscriptions.last_notification_at <= EXCLUDED.last_notification_at`,
      [accountId, f.originalTransactionId, f.productId, f.tierId, f.status, f.originalPurchaseDate, f.periodStart, f.periodEnd, f.willRenew, f.environment, new Date(event.created * 1000)],
    );
    // The webhook cannot refuse a payment that already happened: say so loudly, so a person can refund the duplicate.
    if (f.status === "active") {
      const other = await otherLiveSubscription(client, accountId, f.originalTransactionId, new Date());
      if (other) log("warn", "double_subscription", { accountId, subscription: f.originalTransactionId, provider: "stripe", otherSubscription: other.originalTransactionId, otherProvider: other.provider, via: "stripe_webhook" });
    }
    await client.query("COMMIT");
    return "recorded";
  } catch (e) {
    await client.query("ROLLBACK").catch(() => undefined);
    throw e;
  } finally {
    client.release();
  }
}

/** The calls to Stripe. `fetchImpl` is injected in tests. */
export class StripeClient {
  constructor(
    private readonly key: string,
    private readonly fetchImpl: typeof fetch = fetch,
  ) {}

  private async call<T>(method: "GET" | "POST" | "DELETE", path: string, form?: Record<string, string>): Promise<T> {
    const url = method === "GET" && form ? `${API}${path}?${new URLSearchParams(form)}` : `${API}${path}`;
    const res = await this.fetchImpl(url, {
      method,
      headers: { Authorization: `Bearer ${this.key}`, ...(method === "POST" ? { "Content-Type": "application/x-www-form-urlencoded" } : {}) },
      body: method === "POST" && form ? new URLSearchParams(form).toString() : undefined,
      // A slow Stripe must not hold a database connection for ever (no call is made inside a webhook transaction).
      signal: AbortSignal.timeout(10_000),
    });
    const body = (await res.json().catch(() => ({}))) as { error?: { message?: string; code?: string } } & T;
    if (!res.ok) {
      log("error", "stripe_call_failed", { path, status: res.status, code: body.error?.code });
      throw new StripeError(body.error?.message ?? `Stripe answered ${res.status}`, res.status);
    }
    return body;
  }

  async createCustomer(accountId: string, email: string | null): Promise<string> {
    const form: Record<string, string> = { "metadata[account_id]": accountId };
    if (email) form.email = email;
    return (await this.call<{ id: string }>("POST", "/v1/customers", form)).id;
  }

  async priceIdForLookupKey(lookupKey: string): Promise<string> {
    const r = await this.call<{ data: Array<{ id: string }> }>("GET", "/v1/prices", { "lookup_keys[]": lookupKey, active: "true", limit: "1" });
    const id = r.data[0]?.id;
    if (!id) throw new StripeError(`No active Stripe price with the lookup key ${lookupKey}`, 404);
    return id;
  }

  /** What a plan costs now: the amount in the currency's smallest unit (VAT included), as Stripe has it. */
  async priceForLookupKey(lookupKey: string): Promise<StripePrice> {
    const r = await this.call<{ data: Array<{ unit_amount: number | null; currency: string; recurring?: { interval?: string } | null }> }>("GET", "/v1/prices", {
      "lookup_keys[]": lookupKey,
      active: "true",
      limit: "1",
    });
    const p = r.data[0];
    if (!p || p.unit_amount == null) throw new StripeError(`No active Stripe price with the lookup key ${lookupKey}`, 404);
    return { amount: p.unit_amount, currency: p.currency, interval: p.recurring?.interval ?? "month" };
  }

  /**
   * A subscription Checkout. Danish VAT is Stripe Tax's job: the prices are VAT-inclusive, the address is collected, and a business
   * can enter its VAT number (reverse charge). `customer_update` is what lets Stripe Tax save the address on an existing customer.
   */
  async createCheckout(opts: { customerId: string; priceId: string; accountId: string; successUrl: string; cancelUrl: string; termsUrl: string }): Promise<string> {
    const r = await this.call<{ url: string }>("POST", "/v1/checkout/sessions", {
      mode: "subscription",
      customer: opts.customerId,
      client_reference_id: opts.accountId,
      "line_items[0][price]": opts.priceId,
      "line_items[0][quantity]": "1",
      "subscription_data[metadata][account_id]": opts.accountId,
      "subscription_data[metadata][consent_version]": CONSENT_VERSION,
      ...consentFields(opts.termsUrl),
      success_url: opts.successUrl,
      cancel_url: opts.cancelUrl,
      "automatic_tax[enabled]": "true",
      billing_address_collection: "required",
      "tax_id_collection[enabled]": "true",
      "customer_update[address]": "auto",
      "customer_update[name]": "auto",
      allow_promotion_codes: "false",
    });
    return r.url;
  }

  /**
   * A one-time Checkout for extra Cloud hours. The price (one hour) comes from Stripe by its lookup key, so the amount and whether it
   * includes VAT are set there. The hours and the account ride in the metadata, which the webhook reads when the payment has gone through.
   */
  async createTopupCheckout(opts: { customerId: string; priceId: string; accountId: string; hours: number; successUrl: string; cancelUrl: string; termsUrl: string }): Promise<string> {
    const r = await this.call<{ url: string }>("POST", "/v1/checkout/sessions", {
      mode: "payment",
      customer: opts.customerId,
      client_reference_id: opts.accountId,
      "line_items[0][price]": opts.priceId,
      "line_items[0][quantity]": String(opts.hours),
      "metadata[kind]": TOPUP_KIND,
      "metadata[account_id]": opts.accountId,
      "metadata[hours]": String(opts.hours),
      ...consentFields(opts.termsUrl),
      success_url: opts.successUrl,
      cancel_url: opts.cancelUrl,
      "automatic_tax[enabled]": "true",
      billing_address_collection: "required",
      "tax_id_collection[enabled]": "true",
      "customer_update[address]": "auto",
      "customer_update[name]": "auto",
      allow_promotion_codes: "false",
    });
    return r.url;
  }

  /** A charge, to learn whose it is (a dispute names only the charge). */
  async getCharge(chargeId: string): Promise<StripeCharge> {
    return this.call<StripeCharge>("GET", `/v1/charges/${encodeURIComponent(chargeId)}`);
  }

  /** Stops a subscription now (a refund or a chargeback ended access: it must not bill again). Already cancelled counts as done. */
  async cancelSubscription(subscriptionId: string): Promise<void> {
    try {
      await this.call("DELETE", `/v1/subscriptions/${encodeURIComponent(subscriptionId)}`);
    } catch (e) {
      if (!(e instanceof StripeError && e.status === 404)) throw e;
    }
  }

  async createPortal(customerId: string, returnUrl: string): Promise<string> {
    return (await this.call<{ url: string }>("POST", "/v1/billing_portal/sessions", { customer: customerId, return_url: returnUrl })).url;
  }

  /** Account deletion: stop billing, then remove the customer (which also removes its subscriptions). */
  async deleteCustomer(customerId: string): Promise<void> {
    await this.call("DELETE", `/v1/customers/${encodeURIComponent(customerId)}`);
  }
}

export interface StripePrice {
  /** In the currency's smallest unit (øre, cents). */
  amount: number;
  /** Lower-case ISO code, as Stripe writes it. */
  currency: string;
  interval: string;
}

export class StripeError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
  }
}
