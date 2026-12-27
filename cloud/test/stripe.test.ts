import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";

vi.setConfig({ testTimeout: 60_000 });
import EmbeddedPostgres from "embedded-postgres";
import { createHmac, randomUUID } from "node:crypto";
import { mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createSession } from "../src/accounts.js";
import { createApp } from "../src/app.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { applyEvent, CONSENT_VERSION, mapStatus, priceTiers, StripeClient, StripeError, toFields, verifySignature, type StripeEvent, type StripeSubscription } from "../src/stripe.js";

// Port 54412: the other test files use 54321, 54330/54331/54351/54377/54380, 54390, 54395, 54401 to 54405 and 54410.
const PORT = 54412;
const SECRET = "whsec_test";
const NOW = Date.UTC(2026, 9, 5, 12, 0, 0);
const sec = (ms: number) => Math.floor(ms / 1000);
let pg: EmbeddedPostgres, pool: Pool, cfg: Config;

const sign = (body: string, t = sec(NOW), secret = SECRET) => `t=${t},v1=${createHmac("sha256", secret).update(`${t}.${body}`).digest("hex")}`;

const sub = (o: Partial<StripeSubscription> & { lookup?: string | null } = {}): StripeSubscription => ({
  id: o.id ?? "sub_1",
  customer: o.customer ?? "cus_1",
  status: o.status ?? "active",
  cancel_at_period_end: o.cancel_at_period_end ?? false,
  start_date: sec(NOW - 5 * 86400_000),
  livemode: o.livemode ?? true,
  metadata: o.metadata ?? {},
  items: { data: [{ current_period_start: sec(NOW - 5 * 86400_000), current_period_end: sec(NOW + 25 * 86400_000), price: { lookup_key: o.lookup === undefined ? "skjald_cloud_personal_monthly" : o.lookup } }] },
});
let eventClock = sec(NOW);
const event = (type: string, object: StripeSubscription, created = ++eventClock): StripeEvent => ({ id: `evt_${randomUUID()}`, type, created, data: { object: object as unknown as Record<string, unknown> } });

beforeAll(async () => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-stripe-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: PORT, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  cfg = loadConfig({
    DATABASE_URL: `postgres://t:t@localhost:${PORT}/t`,
    OPENROUTER_API_KEY: "x",
    API_KEYS: "skjald:static-key",
    DATA_DIR: path.join(dir, "data"),
    STRIPE_SECRET_KEY: "sk_test_x",
    STRIPE_WEBHOOK_SECRET: SECRET,
    STRIPE_BILLING_LIVE: "true",
  });
  pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
}, 120_000);

afterAll(async () => {
  await pool?.end().catch(() => {});
  await pg?.stop().catch(() => {});
});

async function account(email: string, customer?: string) {
  const r = await pool.query<{ id: string }>("INSERT INTO accounts (email, stripe_customer_id) VALUES ($1, $2) RETURNING id", [email, customer ?? null]);
  return r.rows[0].id;
}

describe("webhook signature", () => {
  const body = '{"id":"evt_1"}';
  it("accepts a good signature and refuses a wrong secret, a changed body and a stale timestamp", () => {
    expect(verifySignature(body, sign(body), SECRET, NOW)).toBe(true);
    expect(verifySignature(body, sign(body, sec(NOW), "whsec_other"), SECRET, NOW)).toBe(false);
    expect(verifySignature(body + " ", sign(body), SECRET, NOW)).toBe(false);
    expect(verifySignature(body, sign(body, sec(NOW) - 301), SECRET, NOW)).toBe(false);
    expect(verifySignature(body, sign(body, sec(NOW) + 400), SECRET, NOW)).toBe(false);
  });
  it("refuses a missing or malformed header", () => {
    expect(verifySignature(body, undefined, SECRET, NOW)).toBe(false);
    expect(verifySignature(body, "garbage", SECRET, NOW)).toBe(false);
    expect(verifySignature(body, `t=${sec(NOW)}`, SECRET, NOW)).toBe(false);
    expect(verifySignature(body, `t=${sec(NOW)},v1=zz`, SECRET, NOW)).toBe(false);
  });
  it("accepts when any of several v1 signatures matches (a secret being rolled)", () => {
    const good = sign(body).split("v1=")[1];
    expect(verifySignature(body, `t=${sec(NOW)},v1=${"0".repeat(64)},v1=${good}`, SECRET, NOW)).toBe(true);
  });
});

describe("what a Stripe subscription means for us", () => {
  const tiers = priceTiers(cfg ?? ({ STRIPE_PRICE_TIERS: '{"skjald_cloud_personal_monthly":"personal","skjald_cloud_business_monthly":"business"}' } as Config));
  it("maps statuses: paid and trial are active, a failing card is grace, the rest are over, an unpaid first invoice is nothing", () => {
    expect(mapStatus("active")).toBe("active");
    expect(mapStatus("trialing")).toBe("active");
    expect(mapStatus("past_due")).toBe("grace");
    for (const s of ["unpaid", "canceled", "incomplete_expired", "paused"]) expect(mapStatus(s)).toBe("expired");
    expect(mapStatus("incomplete")).toBeNull();
  });
  it("reads the tier from the price's lookup key, the period from the item, and a pending cancel as will-not-renew", () => {
    const f = toFields(sub({ cancel_at_period_end: true, lookup: "skjald_cloud_business_monthly" }), tiers)!;
    expect(f).toMatchObject({ originalTransactionId: "stripe:sub_1", tierId: "business", status: "active", willRenew: false, environment: "production" });
    expect(f.periodEnd.getTime()).toBe(sec(NOW + 25 * 86400_000) * 1000);
  });
  it("also reads the period from the subscription itself (the older API shape)", () => {
    const s = sub();
    const item = s.items!.data![0];
    const old: StripeSubscription = { ...s, current_period_start: item.current_period_start, current_period_end: item.current_period_end, items: { data: [{ price: item.price }] } };
    expect(toFields(old, tiers)?.tierId).toBe("personal");
  });
  it("ignores another product on the same Stripe account, and a test-mode subscription is marked sandbox", () => {
    expect(toFields(sub({ lookup: "maskin_pro_monthly" }), tiers)).toBeNull();
    expect(toFields(sub({ lookup: null }), tiers)).toBeNull();
    expect(toFields(sub({ livemode: false }), tiers)?.environment).toBe("sandbox");
  });
});

describe("recording events", () => {
  it("records a subscription for the account named in its metadata, once, however often Stripe repeats the event", async () => {
    const id = await account("a@example.com");
    const e = event("customer.subscription.created", sub({ id: "sub_meta", metadata: { account_id: id } }));
    expect(await applyEvent(pool, cfg, e)).toBe("recorded");
    expect(await applyEvent(pool, cfg, e)).toBe("duplicate");
    const r = await pool.query("SELECT provider, tier_id, status, product_id FROM subscriptions WHERE account_id = $1", [id]);
    expect(r.rows).toEqual([{ provider: "stripe", tier_id: "personal", status: "active", product_id: "skjald_cloud_personal_monthly" }]);
  });

  it("finds the account by its Stripe customer when the metadata is missing", async () => {
    const id = await account("b@example.com", "cus_b");
    expect(await applyEvent(pool, cfg, event("customer.subscription.created", sub({ id: "sub_b", customer: "cus_b" })))).toBe("recorded");
    expect((await pool.query("SELECT 1 FROM subscriptions WHERE account_id = $1", [id])).rowCount).toBe(1);
  });

  it("does nothing for a subscription that is not ours or whose customer is not an account, and says so", async () => {
    await account("c@example.com", "cus_c");
    expect(await applyEvent(pool, cfg, event("customer.subscription.created", sub({ id: "sub_maskin", customer: "cus_c", lookup: "maskin_pro_monthly" })))).toBe("ignored");
    expect(await applyEvent(pool, cfg, event("customer.subscription.created", sub({ id: "sub_nobody", customer: "cus_nobody" })))).toBe("no_account");
    expect(await applyEvent(pool, cfg, event("invoice.paid", sub()))).toBe("ignored");
    expect((await pool.query("SELECT 1 FROM subscriptions WHERE original_transaction_id IN ('stripe:sub_maskin','stripe:sub_nobody')")).rowCount).toBe(0);
  });

  it("lets a later event update the row (cancelled at period end, then over) and an older one never overwrite a newer one", async () => {
    const id = await account("d@example.com", "cus_d");
    const base = sub({ id: "sub_d", customer: "cus_d" });
    await applyEvent(pool, cfg, event("customer.subscription.created", base, 1000));
    await applyEvent(pool, cfg, event("customer.subscription.updated", { ...base, cancel_at_period_end: true }, 2000));
    const read = async () => (await pool.query("SELECT status, will_renew FROM subscriptions WHERE account_id = $1", [id])).rows[0];
    expect(await read()).toEqual({ status: "active", will_renew: false });
    await applyEvent(pool, cfg, event("customer.subscription.deleted", { ...base, status: "canceled" }, 3000));
    expect(await read()).toEqual({ status: "expired", will_renew: false });
    // Stripe delivers late: the first "active" event arrives again with an old timestamp and a new id.
    await applyEvent(pool, cfg, event("customer.subscription.updated", base, 1500));
    expect(await read()).toEqual({ status: "expired", will_renew: false });
  });

  it("gives the account its plan: the quota logic sees a Stripe subscription like an Apple one", async () => {
    const id = await account("e@example.com", "cus_e");
    await applyEvent(pool, cfg, event("customer.subscription.created", sub({ id: "sub_e", customer: "cus_e", lookup: "skjald_cloud_business_monthly" }, )));
    const { standing } = await import("../src/tiers.js");
    const st = await standing(pool, cfg, id, new Date(NOW));
    expect(st.mode).toBe("plan");
    expect(st.tier?.id).toBe("business");
    expect(st.subscription?.provider).toBe("stripe");
  });
});

// What the fake Stripe answers per lookup key. A key in noPrice has no active price: Stripe answers 404 for it.
const STRIPE_AMOUNTS: Record<string, number> = {
  skjald_cloud_personal_monthly: 4900,
  skjald_cloud_business_monthly: 14900,
  skjald_cloud_29_monthly: 2900,
  skjald_cloud_39_monthly: 3900,
  skjald_cloud_59_monthly: 5900,
  skjald_cloud_79_monthly: 7900,
  skjald_cloud_149_monthly: 14900,
  skjald_cloud_topup_hour: 700,
};

describe("the routes", () => {
  const calls: string[] = [];
  const noPrice = new Set<string>();
  const fakeStripe = {
    createCustomer: async (accountId: string) => (calls.push(`customer:${accountId}`), `cus_${accountId}`),
    priceIdForLookupKey: async (k: string) => (calls.push(`price:${k}`), "price_x"),
    createCheckout: async (o: { customerId: string; priceId: string; termsUrl: string }) => (calls.push(`checkout:${o.customerId}:${o.priceId}:${o.termsUrl}`), "https://checkout.stripe.test/c/1"),
    createTopupCheckout: async (o: { customerId: string; priceId: string; hours: number; termsUrl: string }) => (calls.push(`topup:${o.customerId}:${o.priceId}:${o.hours}:${o.termsUrl}`), "https://checkout.stripe.test/t/1"),
    createPortal: async (c: string) => (calls.push(`portal:${c}`), "https://billing.stripe.test/p/1"),
    deleteCustomer: async (c: string) => void calls.push(`delete:${c}`),
    priceForLookupKey: async (k: string) => {
      calls.push(`amount:${k}`);
      if (noPrice.has(k)) throw new StripeError(`No active Stripe price with the lookup key ${k}`, 404);
      return { amount: STRIPE_AMOUNTS[k] ?? 4900, currency: "dkk", interval: "month" };
    },
  } as unknown as StripeClient;
  const app = () => createApp(pool, cfg, { stripe: fakeStripe, now: () => new Date(NOW) });
  const hdr = (token?: string) => ({ "content-type": "application/json", "x-skjald-client": "mac/0.4.3", ...(token ? { authorization: `Bearer ${token}` } : {}) });
  const signedIn = async (email: string) => {
    const id = await account(email);
    return { id, token: await createSession(pool, cfg, id, { platform: "macos", appVersion: "0.4.3" }, new Date(NOW)) };
  };

  it("takes a signed webhook and shows the plan in /v1/me as bought with a card", async () => {
    const { id, token } = await signedIn("f@example.com");
    const body = JSON.stringify(event("customer.subscription.created", sub({ id: "sub_f", metadata: { account_id: id } })));
    const bad = await app().request("/v1/webhooks/stripe", { method: "POST", body, headers: { "stripe-signature": sign(body, sec(NOW), "whsec_wrong") } });
    expect(bad.status).toBe(400);
    const ok = await app().request("/v1/webhooks/stripe", { method: "POST", body, headers: { "stripe-signature": sign(body) } });
    expect(ok.status).toBe(200);
    const me = await (await app().request("/v1/me", { headers: hdr(token) })).json();
    expect(me.tier.id).toBe("personal");
    expect(me.subscription).toMatchObject({ status: "active", willRenew: true, source: "stripe" });
  });

  it("lists the card prices without a sign-in, read from Stripe once and then kept", async () => {
    calls.length = 0;
    const one = app();
    const first = await one.request("/v1/billing/prices", { headers: { "x-skjald-client": "mac/0.4.3" } });
    expect(first.status).toBe(200);
    expect((await first.json()).prices).toEqual([
      { tier: "personal", amount: 4900, currency: "dkk", interval: "month" },
      { tier: "business", amount: 14900, currency: "dkk", interval: "month" },
      { tier: "cloud29", amount: 2900, currency: "dkk", interval: "month" },
      { tier: "cloud39", amount: 3900, currency: "dkk", interval: "month" },
      { tier: "cloud59", amount: 5900, currency: "dkk", interval: "month" },
      { tier: "cloud79", amount: 7900, currency: "dkk", interval: "month" },
      { tier: "cloudunlimited", amount: 14900, currency: "dkk", interval: "month" },
    ]);
    const n = calls.length;
    await one.request("/v1/billing/prices", { headers: { "x-skjald-client": "mac/0.4.3" } });
    expect(calls.length).toBe(n); // the second answer came from the cache
  });

  it("leaves out a plan that has no active price in Stripe, and fails only when none has one", async () => {
    noPrice.add("skjald_cloud_personal_monthly");
    noPrice.add("skjald_cloud_business_monthly");
    const some = await app().request("/v1/billing/prices", { headers: { "x-skjald-client": "mac/0.4.3" } });
    expect(some.status).toBe(200);
    expect((await some.json()).prices.map((p: { tier: string }) => p.tier)).toEqual(["cloud29", "cloud39", "cloud59", "cloud79", "cloudunlimited"]);
    for (const k of Object.keys(STRIPE_AMOUNTS)) noPrice.add(k);
    const none = await app().request("/v1/billing/prices", { headers: { "x-skjald-client": "mac/0.4.3" } });
    expect(none.status).toBe(502);
    noPrice.clear();
  });

  it("sells Cloud 29, 39, 59, 79 and Cloud Unlimited by card: checkout takes the tier, and the paid subscription gives 36,000, 54,000, 81,000, 126,000 and 540,000 words (60 hours)", async () => {
    const { standing } = await import("../src/tiers.js");
    for (const [tier, key, words] of [["cloud29", "skjald_cloud_29_monthly", 36000], ["cloud39", "skjald_cloud_39_monthly", 54000], ["cloud59", "skjald_cloud_59_monthly", 81000], ["cloud79", "skjald_cloud_79_monthly", 126000], ["cloudunlimited", "skjald_cloud_149_monthly", 540000]] as const) {
      calls.length = 0;
      const { id, token } = await signedIn(`${tier}@example.com`);
      const r = await app().request("/v1/billing/checkout", { method: "POST", headers: hdr(token), body: JSON.stringify({ tier }) });
      expect(r.status).toBe(200);
      expect(calls).toContain(`price:${key}`);
      const body = JSON.stringify(event("customer.subscription.created", sub({ id: `sub_${tier}`, lookup: key, metadata: { account_id: id } })));
      expect((await app().request("/v1/webhooks/stripe", { method: "POST", body, headers: { "stripe-signature": sign(body) } })).status).toBe(200);
      const me = await (await app().request("/v1/me", { headers: hdr(token) })).json();
      expect(me.tier).toMatchObject({ id: tier, wordsPerPeriod: words });
      expect(me.subscription).toMatchObject({ status: "active", source: "stripe" });
      expect((await standing(pool, cfg, id, new Date(NOW))).limitWords).toBe(words);
    }
  });

  it("sells extra hours: refused without a plan, a Checkout for the hours with one, and the paid webhook puts them on the balance once", async () => {
    const { standing } = await import("../src/tiers.js");
    const { recordJobUsage } = await import("../src/usage.js");
    const { id, token } = await signedIn("topup@example.com");
    const ask = (hours: unknown) => app().request("/v1/billing/topup", { method: "POST", headers: hdr(token), body: JSON.stringify({ hours }) });
    expect((await ask(10)).status).toBe(409); // no plan yet
    const planBody = JSON.stringify(event("customer.subscription.created", sub({ id: "sub_topup", lookup: "skjald_cloud_29_monthly", metadata: { account_id: id } })));
    await app().request("/v1/webhooks/stripe", { method: "POST", body: planBody, headers: { "stripe-signature": sign(planBody) } });
    for (const bad of [0, 1, 2, 5, 15, 41, 50, 1.5, "10"]) expect((await ask(bad)).status).toBe(400);
    calls.length = 0;
    const r = await ask(10);
    expect(r.status).toBe(200);
    expect((await r.json()).url).toBe("https://checkout.stripe.test/t/1");
    expect(calls).toContain("price:skjald_cloud_topup_hour");
    expect(calls.some((c) => c.startsWith("topup:") && c.endsWith(":price_x:10:https://skjald.app/terms"))).toBe(true);

    const session = (sid: string, extra: Record<string, unknown> = {}) => ({ id: sid, mode: "payment", payment_status: "paid", amount_total: 7000, currency: "dkk", metadata: { kind: "cloud_topup", account_id: id, hours: "10" }, ...extra });
    const post = async (type: string, obj: Record<string, unknown>) => {
      const body = JSON.stringify({ id: `evt_${randomUUID()}`, type, created: ++eventClock, data: { object: obj } });
      return app().request("/v1/webhooks/stripe", { method: "POST", body, headers: { "stripe-signature": sign(body) } });
    };
    await post("checkout.session.completed", session("cs_unpaid", { payment_status: "unpaid" })); // a delayed payment not made yet
    await post("checkout.session.completed", session("cs_other", { metadata: { account_id: id, hours: "10" } })); // not one of our top-ups
    expect((await pool.query("SELECT 1 FROM topups WHERE account_id = $1", [id])).rowCount).toBe(0);
    expect((await post("checkout.session.completed", session("cs_1"))).status).toBe(200);
    expect((await post("checkout.session.async_payment_succeeded", session("cs_1"))).status).toBe(200); // the same session again
    expect((await pool.query("SELECT hours, words, amount FROM topups WHERE account_id = $1", [id])).rows).toEqual([{ hours: 10, words: 90000, amount: 7000 }]);

    // 36,000 plan words plus 90,000 bought: 126,000 in all, and /v1/me shows the bought part.
    let st = await standing(pool, cfg, id, new Date(NOW));
    expect(st).toMatchObject({ limitWords: 126000, usedWords: 0, topupWords: 90000 });
    expect((await (await app().request("/v1/me", { headers: hdr(token) })).json()).usage).toMatchObject({ limitWords: 126000, topupWords: 90000 });

    // A job that fits in the plan leaves the balance alone.
    const run = async (words: number) => {
      const jobId = randomUUID();
      await pool.query("INSERT INTO jobs (id, app_id, account_id, status, request) VALUES ($1,$2,$3,'done','{}')", [jobId, `account:${id}`, id]);
      await recordJobUsage(pool, cfg, { id: jobId, accountId: id, words, audioSeconds: 60, costUsd: 0 }, new Date(NOW));
    };
    await run(30000);
    st = await standing(pool, cfg, id, new Date(NOW));
    expect(st).toMatchObject({ usedWords: 30000, topupWords: 90000 });
    // Six thousand plan words are left, so 10,000 more takes 4,000 from the balance, and nothing is counted twice.
    await run(10000);
    st = await standing(pool, cfg, id, new Date(NOW));
    expect(st).toMatchObject({ usedWords: 36000, topupWords: 86000, limitWords: 122000 });
    // The plan is spent: the next words come from the balance only.
    await run(5000);
    st = await standing(pool, cfg, id, new Date(NOW));
    expect(st).toMatchObject({ usedWords: 36000, topupWords: 81000, limitWords: 117000 });
    // A new period gives the plan's words back, and the balance that is left carries over.
    const later = new Date(NOW + 35 * 86400_000);
    await pool.query("UPDATE subscriptions SET period_end = $2 WHERE account_id = $1", [id, new Date(NOW + 60 * 86400_000)]);
    st = await standing(pool, cfg, id, later);
    expect(st).toMatchObject({ usedWords: 0, topupWords: 81000, limitWords: 117000 });
  });

  it("a full card refund takes the top-up hours off the balance, a partial one and an unrelated charge do not, and a repeated purchase event does not bring them back", async () => {
    const { standing } = await import("../src/tiers.js");
    const { id } = await signedIn("topup-refund@example.com");
    const post = async (type: string, obj: Record<string, unknown>) => {
      const body = JSON.stringify({ id: `evt_${randomUUID()}`, type, created: ++eventClock, data: { object: obj } });
      return app().request("/v1/webhooks/stripe", { method: "POST", body, headers: { "stripe-signature": sign(body) } });
    };
    const planBody = JSON.stringify(event("customer.subscription.created", sub({ id: "sub_refund", lookup: "skjald_cloud_29_monthly", metadata: { account_id: id } })));
    await app().request("/v1/webhooks/stripe", { method: "POST", body: planBody, headers: { "stripe-signature": sign(planBody) } });
    const session = { id: "cs_refund", mode: "payment", payment_status: "paid", payment_intent: "pi_refund", amount_total: 7000, currency: "dkk", metadata: { kind: "cloud_topup", account_id: id, hours: "10" } };
    await post("checkout.session.completed", session);
    const balance = async () => (await standing(pool, cfg, id, new Date(NOW))).topupWords;
    expect(await balance()).toBe(90000);

    await post("charge.refunded", { id: "ch_other", payment_intent: "pi_not_ours", refunded: true }); // not a top-up
    await post("charge.refunded", { id: "ch_nopi", refunded: true }); // no payment on the charge
    await post("charge.refunded", { id: "ch_part", payment_intent: "pi_refund", refunded: false }); // part of the money back
    expect(await balance()).toBe(90000);
    expect((await pool.query("SELECT refunded_at FROM topups WHERE id = 'cs_refund'")).rows[0].refunded_at).toBeNull();

    expect((await post("charge.refunded", { id: "ch_full", payment_intent: "pi_refund", refunded: true })).status).toBe(200);
    expect(await balance()).toBe(0);
    expect((await pool.query("SELECT refunded_at FROM topups WHERE id = 'cs_refund'")).rows[0].refunded_at).not.toBeNull();

    // The delayed-payment event for the same session arrives late: the refunded row stays refunded.
    await post("checkout.session.async_payment_succeeded", session);
    expect(await balance()).toBe(0);
    expect((await pool.query("SELECT count(*)::int AS n FROM topups WHERE account_id = $1", [id])).rows[0].n).toBe(1);
  });

  it("hours already used from a refunded top-up are not taken from the next top-up", async () => {
    const { standing } = await import("../src/tiers.js");
    const { id } = await signedIn("topup-refund-used@example.com");
    const post = async (type: string, obj: Record<string, unknown>) => {
      const body = JSON.stringify({ id: `evt_${randomUUID()}`, type, created: ++eventClock, data: { object: obj } });
      return app().request("/v1/webhooks/stripe", { method: "POST", body, headers: { "stripe-signature": sign(body) } });
    };
    const planBody = JSON.stringify(event("customer.subscription.created", sub({ id: "sub_refund_used", lookup: "skjald_cloud_29_monthly", metadata: { account_id: id } })));
    await app().request("/v1/webhooks/stripe", { method: "POST", body: planBody, headers: { "stripe-signature": sign(planBody) } });
    const pack = (n: string) => ({ id: `cs_${n}`, mode: "payment", payment_status: "paid", payment_intent: `pi_${n}`, amount_total: 7000, currency: "dkk", metadata: { kind: "cloud_topup", account_id: id, hours: "10" } });
    const balance = async () => (await standing(pool, cfg, id, new Date(NOW))).topupWords;
    await post("checkout.session.completed", pack("first"));
    // Four of the ten hours are used (36,000 words) before the refund.
    await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial, counted_at, from_topup) VALUES ($1,$2,36000,false,$3,36000)", [randomUUID(), id, new Date(NOW)]);
    expect(await balance()).toBe(54000);

    await post("charge.refunded", { id: "ch_first", payment_intent: "pi_first", refunded: true });
    expect(await balance()).toBe(0);
    expect((await pool.query("SELECT absorbed_words::int AS n FROM topups WHERE id = 'cs_first'")).rows[0].n).toBe(36000); // the shortfall, recorded
    await post("charge.refunded", { id: "ch_first", payment_intent: "pi_first", refunded: true }); // the same event again
    expect((await pool.query("SELECT absorbed_words::int AS n FROM topups WHERE id = 'cs_first'")).rows[0].n).toBe(36000);

    // A fresh pack is worth its full ten hours: the old shortfall is not charged to it.
    await post("checkout.session.completed", pack("second"));
    expect(await balance()).toBe(90000);
  });

  it("still refuses a tier that is not sold by card", async () => {
    const { token } = await signedIn("enterprise-try@example.com");
    const r = await app().request("/v1/billing/checkout", { method: "POST", headers: hdr(token), body: JSON.stringify({ tier: "enterprise" }) });
    expect(r.status).toBe(400);
  });

  it("starts a checkout for a signed-in account: one Stripe customer, kept, and the price found by its lookup key", async () => {
    calls.length = 0;
    const { id, token } = await signedIn("g@example.com");
    const r = await app().request("/v1/billing/checkout", { method: "POST", headers: hdr(token), body: JSON.stringify({ tier: "business" }) });
    expect(r.status).toBe(200);
    expect((await r.json()).url).toBe("https://checkout.stripe.test/c/1");
    expect(calls).toEqual([`customer:${id}`, "price:skjald_cloud_business_monthly", `checkout:cus_${id}:price_x:https://skjald.app/terms`]);
    calls.length = 0;
    await app().request("/v1/billing/checkout", { method: "POST", headers: hdr(token), body: JSON.stringify({ tier: "personal" }) });
    expect(calls[0]).toBe("price:skjald_cloud_personal_monthly"); // the customer was kept, not made again
  });

  it("refuses what it should: no session, a plan we do not sell, and a portal for someone who never paid by card", async () => {
    expect((await app().request("/v1/billing/checkout", { method: "POST", headers: hdr(), body: JSON.stringify({ tier: "personal" }) })).status).toBe(401);
    const { token } = await signedIn("h@example.com");
    expect((await app().request("/v1/billing/checkout", { method: "POST", headers: hdr(token), body: JSON.stringify({ tier: "pro" }) })).status).toBe(400);
    const portal = await app().request("/v1/billing/portal", { method: "POST", headers: hdr(token) });
    expect(portal.status).toBe(404);
    expect((await portal.json()).error).toMatch(/App Store/);
  });

  it("opens the portal for a customer, and stops the card subscription before it deletes an account", async () => {
    calls.length = 0;
    const id = await account("i@example.com", "cus_i");
    const token = await createSession(pool, cfg, id, { platform: "macos", appVersion: "0.4.3" }, new Date(NOW));
    const portal = await app().request("/v1/billing/portal", { method: "POST", headers: hdr(token) });
    expect((await portal.json()).url).toBe("https://billing.stripe.test/p/1");
    const del = await app().request("/v1/accounts/me", { method: "DELETE", headers: hdr(token) });
    expect(del.status).toBe(204);
    expect(calls).toContain("delete:cus_i");
    expect((await pool.query("SELECT 1 FROM accounts WHERE id = $1", [id])).rowCount).toBe(0);
  });

  it("keeps the account when Stripe cannot cancel the subscription: a deleted account must not keep being billed", async () => {
    const id = await account("j@example.com", "cus_j");
    const token = await createSession(pool, cfg, id, { platform: "macos", appVersion: "0.4.3" }, new Date(NOW));
    const failing = { ...fakeStripe, deleteCustomer: async () => { throw new StripeError("down", 500); } } as unknown as StripeClient;
    const r = await createApp(pool, cfg, { stripe: failing, now: () => new Date(NOW) }).request("/v1/accounts/me", { method: "DELETE", headers: hdr(token) });
    expect(r.status).toBe(502);
    expect((await pool.query("SELECT 1 FROM accounts WHERE id = $1", [id])).rowCount).toBe(1);
  });
});

describe("card billing switched off", () => {
  const calls: string[] = [];
  const fakeStripe = {
    createCustomer: async () => (calls.push("customer"), "cus_x"),
    priceIdForLookupKey: async () => (calls.push("price"), "price_x"),
    createCheckout: async () => (calls.push("checkout"), "https://checkout.stripe.test/c/1"),
    createTopupCheckout: async () => (calls.push("topup"), "https://checkout.stripe.test/t/1"),
  } as unknown as StripeClient;
  const offApp = () => createApp(pool, { ...cfg, STRIPE_BILLING_LIVE: "false" }, { stripe: fakeStripe, now: () => new Date(NOW) });

  it("sells nothing: checkout and top-up answer 503 before they reach Stripe", async () => {
    const id = await account("off1@example.com");
    const token = await createSession(pool, cfg, id, { platform: "macos", appVersion: "0.4.3" }, new Date(NOW));
    const hdr = { "content-type": "application/json", "x-skjald-client": "mac/0.4.3", authorization: `Bearer ${token}` };
    const a = await offApp().request("/v1/billing/checkout", { method: "POST", headers: hdr, body: JSON.stringify({ tier: "personal" }) });
    const b = await offApp().request("/v1/billing/topup", { method: "POST", headers: hdr, body: JSON.stringify({ hours: 10 }) });
    expect([a.status, b.status]).toEqual([503, 503]);
    expect(calls).toEqual([]);
  });

  it("records nothing from a signed webhook (a plan, a top-up, a refund, a dispute), writes no event row, and still answers 200", async () => {
    const id = await account("off2@example.com");
    const ev = event("customer.subscription.created", sub({ id: "sub_off", metadata: { account_id: id } }));
    const body = JSON.stringify(ev);
    const post = (b: string, sig = sign(b)) => offApp().request("/v1/webhooks/stripe", { method: "POST", body: b, headers: { "stripe-signature": sig } });
    const r = await post(body);
    expect(r.status).toBe(200);
    expect((await pool.query("SELECT 1 FROM subscriptions WHERE original_transaction_id = 'stripe:sub_off'")).rowCount).toBe(0);
    expect((await pool.query("SELECT 1 FROM stripe_events WHERE id = $1", [ev.id])).rowCount).toBe(0);
    // A top-up payment and a full refund are ignored the same way.
    const topup = JSON.stringify({ id: `evt_${randomUUID()}`, type: "checkout.session.completed", created: ++eventClock, data: { object: { id: "cs_off_topup", mode: "payment", payment_status: "paid", amount_total: 7000, currency: "dkk", metadata: { kind: "cloud_topup", account_id: id, hours: "10" }, payment_intent: "pi_off" } } });
    const refund = JSON.stringify({ id: `evt_${randomUUID()}`, type: "charge.refunded", created: ++eventClock, data: { object: { id: "ch_off", payment_intent: "pi_off", refunded: true } } });
    expect([(await post(topup)).status, (await post(refund)).status]).toEqual([200, 200]);
    expect((await pool.query("SELECT 1 FROM topups WHERE account_id = $1", [id])).rowCount).toBe(0);
    expect((await pool.query("SELECT 1 FROM stripe_events WHERE id IN ($1, $2)", [JSON.parse(topup).id, JSON.parse(refund).id])).rowCount).toBe(0);
    // The signature is still checked while billing is off.
    expect((await post(body, sign(body, sec(NOW), "whsec_wrong"))).status).toBe(400);
  });

  it("an empty value counts as off, and the same signed event is recorded once the switch is on", async () => {
    expect(loadConfig({ DATABASE_URL: "postgres://x", OPENROUTER_API_KEY: "x", API_KEYS: "skjald:k", STRIPE_BILLING_LIVE: "" }).STRIPE_BILLING_LIVE).toBe("false");
    const id = await account("off3@example.com");
    const body = JSON.stringify(event("customer.subscription.created", sub({ id: "sub_off_then_on", metadata: { account_id: id } })));
    const send = (app: ReturnType<typeof offApp>) => app.request("/v1/webhooks/stripe", { method: "POST", body, headers: { "stripe-signature": sign(body) } });
    expect((await send(offApp())).status).toBe(200);
    expect((await pool.query("SELECT 1 FROM subscriptions WHERE original_transaction_id = 'stripe:sub_off_then_on'")).rowCount).toBe(0);
    const on = createApp(pool, cfg, { stripe: fakeStripe, now: () => new Date(NOW) });
    expect((await send(on)).status).toBe(200);
    expect((await pool.query("SELECT 1 FROM subscriptions WHERE original_transaction_id = 'stripe:sub_off_then_on'")).rowCount).toBe(1);
  });

  it("defaults to off, so a deploy that does not name the switch sells nothing", () => {
    expect(loadConfig({ DATABASE_URL: "postgres://x", OPENROUTER_API_KEY: "x", API_KEYS: "skjald:k" }).STRIPE_BILLING_LIVE).toBe("false");
  });
});

describe("the consent answer on a paid checkout", () => {
  it("warns when a paid subscription or top-up session has no accepted terms, and stays quiet when it has", async () => {
    const lines: string[] = [];
    const spy = vi.spyOn(console, "log").mockImplementation(((line: unknown) => void lines.push(String(line))) as never);
    const session = (id: string, consent: unknown) => ({ id: `evt_${randomUUID()}`, type: "checkout.session.completed", created: sec(NOW), data: { object: { id, mode: "subscription", payment_status: "paid", consent } } }) as unknown as StripeEvent;
    try {
      await applyEvent(pool, cfg, session("cs_no_consent", null));
      await applyEvent(pool, cfg, session("cs_consent", { terms_of_service: "accepted" }));
    } finally {
      spy.mockRestore();
    }
    const warned = lines.filter((l) => l.includes("checkout_without_consent"));
    expect(warned).toHaveLength(1);
    expect(warned[0]).toContain("cs_no_consent");
  });
});

describe("the Stripe client", () => {
  it("asks for a VAT-aware subscription checkout with the account in the metadata", async () => {
    let seen: { url: string; body: string; auth: string } | undefined;
    const client = new StripeClient("sk_test_k", (async (url: string, init: RequestInit) => {
      seen = { url, body: String(init.body), auth: String((init.headers as Record<string, string>).Authorization) };
      return Response.json({ url: "https://checkout.stripe.com/x" });
    }) as unknown as typeof fetch);
    await client.createCheckout({ customerId: "cus_1", priceId: "price_1", accountId: "acc_1", successUrl: "https://s", cancelUrl: "https://c", termsUrl: "https://t.test/terms" });
    const form = new URLSearchParams(seen!.body);
    expect(seen!.url).toBe("https://api.stripe.com/v1/checkout/sessions");
    expect(seen!.auth).toBe("Bearer sk_test_k");
    expect(form.get("mode")).toBe("subscription");
    expect(form.get("automatic_tax[enabled]")).toBe("true");
    expect(form.get("billing_address_collection")).toBe("required");
    expect(form.get("tax_id_collection[enabled]")).toBe("true");
    expect(form.get("customer_update[address]")).toBe("auto");
    expect(form.get("subscription_data[metadata][account_id]")).toBe("acc_1");
    expect(form.get("client_reference_id")).toBe("acc_1");
    // The withdrawal-right consent: a required box, linking the terms, that the buyer cannot pay without.
    expect(form.get("consent_collection[terms_of_service]")).toBe("required");
    expect(form.get("custom_text[terms_of_service_acceptance][message]")).toContain("(https://t.test/terms)");
    expect(form.get("custom_text[terms_of_service_acceptance][message]")).toContain("right of withdrawal");
    expect(form.get("metadata[consent_version]")).toBe(CONSENT_VERSION);
    expect(form.get("subscription_data[metadata][consent_version]")).toBe(CONSENT_VERSION);
  });

  it("asks for a one-time payment for the hours, with the hours and the account in the metadata", async () => {
    let body = "";
    const client = new StripeClient("sk_test_k", (async (_url: string, init: RequestInit) => {
      body = String(init.body);
      return Response.json({ url: "https://checkout.stripe.com/t" });
    }) as unknown as typeof fetch);
    await client.createTopupCheckout({ customerId: "cus_1", priceId: "price_h", accountId: "acc_1", hours: 3, successUrl: "https://s", cancelUrl: "https://c", termsUrl: "https://t.test/terms" });
    const form = new URLSearchParams(body);
    expect(form.get("mode")).toBe("payment");
    expect(form.get("line_items[0][price]")).toBe("price_h");
    expect(form.get("line_items[0][quantity]")).toBe("3");
    expect(form.get("metadata[kind]")).toBe("cloud_topup");
    expect(form.get("metadata[hours]")).toBe("3");
    expect(form.get("metadata[account_id]")).toBe("acc_1");
    expect(form.get("automatic_tax[enabled]")).toBe("true");
    expect(form.get("consent_collection[terms_of_service]")).toBe("required");
    expect(form.get("metadata[consent_version]")).toBe(CONSENT_VERSION);
  });

  it("turns a Stripe error into a StripeError and a missing price into a 404", async () => {
    const down = new StripeClient("k", (async () => Response.json({ error: { message: "nope", code: "x" } }, { status: 402 })) as unknown as typeof fetch);
    await expect(down.createPortal("cus", "https://r")).rejects.toBeInstanceOf(StripeError);
    const empty = new StripeClient("k", (async () => Response.json({ data: [] })) as unknown as typeof fetch);
    await expect(empty.priceIdForLookupKey("nope")).rejects.toMatchObject({ status: 404 });
  });
});
