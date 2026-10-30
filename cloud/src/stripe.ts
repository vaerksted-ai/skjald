import { createHmac, timingSafeEqual } from "node:crypto";
import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import { log } from "./log.js";
import type { SubStatus } from "./tiers.js";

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

/** Records one webhook event. Returns what happened, for the log. Safe to call twice with the same event. */
export async function applyEvent(pool: Pool, cfg: Config, event: StripeEvent): Promise<"duplicate" | "ignored" | "recorded" | "no_account"> {
  const client = await pool.connect();
  try {
    await client.query("BEGIN");
    const seen = await client.query("INSERT INTO stripe_events (id, type) VALUES ($1, $2) ON CONFLICT (id) DO NOTHING", [event.id, event.type]);
    if ((seen.rowCount ?? 0) === 0) {
      await client.query("ROLLBACK");
      return "duplicate";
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
  async createCheckout(opts: { customerId: string; priceId: string; accountId: string; successUrl: string; cancelUrl: string }): Promise<string> {
    const r = await this.call<{ url: string }>("POST", "/v1/checkout/sessions", {
      mode: "subscription",
      customer: opts.customerId,
      client_reference_id: opts.accountId,
      "line_items[0][price]": opts.priceId,
      "line_items[0][quantity]": "1",
      "subscription_data[metadata][account_id]": opts.accountId,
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
