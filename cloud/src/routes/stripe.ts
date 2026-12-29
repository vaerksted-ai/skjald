import { z } from "zod";
import type { App, Ctx } from "../context.js";
import { log } from "../log.js";
import { otherLiveSubscription } from "../subscriptions.js";
import { standing } from "../tiers.js";
import { applyEvent, priceTiers, StripeError, verifySignature, type StripeEvent } from "../stripe.js";

// Sold in packs of 10 hours (70 kr): a 7 kr sale would lose over a quarter of itself to Stripe's fixed fee. 10 is the step, so a bigger pack can follow.
const TOPUP_PACK_HOURS = 10;
const TopupBody = z.object({ hours: z.number().int().min(TOPUP_PACK_HOURS).max(40).multipleOf(TOPUP_PACK_HOURS) });
const CheckoutBody = z.object({ tier: z.enum(["personal", "business", "cloud29", "cloud39", "cloud59", "cloud79", "cloudunlimited"]) });

/**
 * POST /v1/webhooks/stripe (public: Stripe calls it, verified by signature). Registered before the auth middleware.
 * 200 for every verified event (Stripe retries anything else); 400 for a bad signature; 500 on our own failure so Stripe retries.
 */
export function registerStripeWebhookRoute(app: App, ctx: Ctx): void {
  app.post("/v1/webhooks/stripe", async (c) => {
    const secret = ctx.cfg.STRIPE_WEBHOOK_SECRET;
    if (!secret) return c.json({ error: "Stripe is not configured on this server" }, 503);
    const raw = await c.req.text();
    if (!verifySignature(raw, c.req.header("stripe-signature"), secret, ctx.now().getTime())) return c.json({ error: "Invalid signature" }, 400);
    let event: StripeEvent;
    try {
      event = JSON.parse(raw) as StripeEvent;
    } catch {
      return c.json({ error: "Invalid body" }, 400);
    }
    // Billing is off: a verified event is logged and acknowledged, and nothing is written (no subscription, top-up, refund or dispute, and no
    // stripe_events row, so the event can be replayed from the Stripe Dashboard once billing is on).
    if (ctx.cfg.STRIPE_BILLING_LIVE !== "true") {
      log("info", "stripe_event_ignored_billing_off", { type: event.type, id: event.id });
      return c.json({ ok: true }, 200);
    }
    try {
      const outcome = await applyEvent(ctx.pool, ctx.cfg, event, ctx.stripe, ctx.now());
      log("info", "stripe_event", { type: event.type, outcome });
      return c.json({ ok: true }, 200);
    } catch (e) {
      log("error", "stripe_event_failed", { type: event.type, error: (e as Error).message });
      return c.json({ error: "Could not process, retry" }, 500);
    }
  });
}

/** POST /v1/billing/checkout {tier} and POST /v1/billing/portal: each answers {url} to open in the browser. After the auth middleware. */
/**
 * GET /v1/billing/prices (public, so the signed-out page can show them): what each card plan costs, read from Stripe so
 * the app never holds a price of its own. Cached for ten minutes; a Stripe failure is a 502 and the app shows plans without prices.
 */
export function registerStripePricesRoute(app: App, ctx: Ctx): void {
  const TTL_MS = 10 * 60 * 1000;
  type Prices = Array<{ tier: string; amount: number; currency: string; interval: string }>;
  let cached: { at: number; prices: Prices; topup: { amount: number; currency: string; unit: "hour" } | null } | null = null;

  app.get("/v1/billing/prices", async (c) => {
    if (!ctx.stripe) return c.json({ error: "Card payments are not configured on this server" }, 503);
    const now = ctx.now().getTime();
    if (cached && now - cached.at < TTL_MS) return c.json({ prices: cached.prices, topup: cached.topup }, 200);
    try {
      const stripe = ctx.stripe;
      // A tier in the map with no active price in Stripe (a retired plan) is left out; the page fails only when nothing is left.
      const settled = await Promise.allSettled(
        Object.entries(priceTiers(ctx.cfg)).map(async ([lookupKey, tier]) => ({ tier, ...(await stripe.priceForLookupKey(lookupKey)) })),
      );
      const prices = settled.flatMap((r) => (r.status === "fulfilled" ? [r.value] : []));
      if (prices.length === 0) {
        const failed = settled.find((r): r is PromiseRejectedResult => r.status === "rejected");
        if (failed) throw failed.reason;
      }
      // The price of one extra hour, for the row below the plan cards. Left out (null) when Stripe has none: the plans still show.
      const topup = await stripe.priceForLookupKey(ctx.cfg.STRIPE_TOPUP_LOOKUP_KEY).then(
        (p) => ({ amount: p.amount, currency: p.currency, unit: "hour" as const }),
        () => null,
      );
      cached = { at: now, prices, topup };
      return c.json({ prices, topup }, 200);
    } catch (e) {
      if (e instanceof StripeError) return c.json({ error: "Prices are not available right now." }, 502);
      throw e;
    }
  });
}

export function registerStripeBillingRoutes(app: App, ctx: Ctx): void {
  const { pool, cfg } = ctx;

  /** The Stripe customer of this account: made on first use, kept on the account. */
  async function customerFor(accountId: string): Promise<string> {
    const acc = await pool.query("SELECT email, stripe_customer_id FROM accounts WHERE id = $1", [accountId]);
    if (acc.rows[0]?.stripe_customer_id) return acc.rows[0].stripe_customer_id;
    const id = await ctx.stripe!.createCustomer(accountId, acc.rows[0]?.email ?? null);
    // Two taps at once could make two customers: the column is unique, so the loser keeps the winner's.
    const r = await pool.query("UPDATE accounts SET stripe_customer_id = COALESCE(stripe_customer_id, $2) WHERE id = $1 RETURNING stripe_customer_id", [accountId, id]);
    return r.rows[0].stripe_customer_id;
  }

  app.post("/v1/billing/checkout", async (c) => {
    const accountId = c.get("accountId");
    if (!accountId) return c.json({ error: "Sign in to subscribe" }, 403);
    if (!ctx.stripe || cfg.STRIPE_BILLING_LIVE !== "true") return c.json({ error: "Card payments are not configured on this server" }, 503);
    const body = CheckoutBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: 'Send {"tier":"personal"|"business"|"cloud29"|"cloud39"|"cloud59"|"cloud79"|"cloudunlimited"}' }, 400);
    const lookupKey = Object.entries(priceTiers(cfg)).find(([, tier]) => tier === body.data.tier)?.[0];
    if (!lookupKey) return c.json({ error: "That plan is not for sale here" }, 422);
    // One paid plan at a time, whichever store sold it: the client checks too, but the server is the authority.
    const live = await otherLiveSubscription(pool, accountId, null, ctx.now());
    if (live) {
      const where = live.provider === "apple" ? "in Settings on your device (App Store)" : "on the billing page";
      return c.json({ error: `This account already has an active Skjald Cloud plan. To change it, manage it ${where}.`, code: "already_subscribed", source: live.provider }, 409);
    }
    try {
      const url = await ctx.stripe.createCheckout({
        customerId: await customerFor(accountId),
        priceId: await ctx.stripe.priceIdForLookupKey(lookupKey),
        accountId,
        successUrl: cfg.STRIPE_SUCCESS_URL,
        cancelUrl: cfg.STRIPE_CANCEL_URL,
        termsUrl: cfg.STRIPE_TERMS_URL,
      });
      return c.json({ url }, 200);
    } catch (e) {
      if (e instanceof StripeError) return c.json({ error: "Could not start the payment. Try again in a moment." }, 502);
      throw e;
    }
  });

  /**
   * POST /v1/billing/topup {hours}: buy extra Cloud hours by card, in packs of 10 hours. Needs a live Cloud plan (the extra hours are for someone who has used
   * theirs). Answers {url} to open, like the plan checkout; the hours land on the balance when the webhook sees the payment.
   */
  app.post("/v1/billing/topup", async (c) => {
    const accountId = c.get("accountId");
    if (!accountId) return c.json({ error: "Sign in to buy more hours" }, 403);
    if (!ctx.stripe || cfg.STRIPE_BILLING_LIVE !== "true") return c.json({ error: "Card payments are not configured on this server" }, 503);
    const body = TopupBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: 'Send {"hours": 10, 20, 30 or 40}' }, 400);
    const st = await standing(pool, cfg, accountId, ctx.now());
    if (st.mode !== "plan" || !st.subscription) return c.json({ error: "Extra hours go with a Cloud plan. Choose a plan first." }, 409);
    try {
      const url = await ctx.stripe.createTopupCheckout({
        customerId: await customerFor(accountId),
        priceId: await ctx.stripe.priceIdForLookupKey(cfg.STRIPE_TOPUP_LOOKUP_KEY),
        accountId,
        hours: body.data.hours,
        successUrl: cfg.STRIPE_SUCCESS_URL,
        cancelUrl: cfg.STRIPE_CANCEL_URL,
        termsUrl: cfg.STRIPE_TERMS_URL,
      });
      return c.json({ url }, 200);
    } catch (e) {
      if (e instanceof StripeError) return c.json({ error: "Could not start the payment. Try again in a moment." }, 502);
      throw e;
    }
  });

  app.post("/v1/billing/portal", async (c) => {
    const accountId = c.get("accountId");
    if (!accountId) return c.json({ error: "Sign in to manage a subscription" }, 403);
    if (!ctx.stripe) return c.json({ error: "Card payments are not configured on this server" }, 503);
    const acc = await pool.query("SELECT stripe_customer_id FROM accounts WHERE id = $1", [accountId]);
    const customer: string | undefined = acc.rows[0]?.stripe_customer_id;
    if (!customer) return c.json({ error: "There is no card subscription to manage. App Store subscriptions are managed in Settings on your device." }, 404);
    try {
      return c.json({ url: await ctx.stripe.createPortal(customer, cfg.STRIPE_SUCCESS_URL) }, 200);
    } catch (e) {
      if (e instanceof StripeError) return c.json({ error: "Could not open the billing page. Try again in a moment." }, 502);
      throw e;
    }
  });
}
