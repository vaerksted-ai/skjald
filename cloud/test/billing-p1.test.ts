import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";

vi.setConfig({ testTimeout: 60_000 });
import EmbeddedPostgres from "embedded-postgres";
import { randomUUID } from "node:crypto";
import { mkdtemp } from "node:fs/promises";
import pgDriver from "pg";
import os from "node:os";
import path from "node:path";
import { createSession } from "../src/accounts.js";
import { createApp } from "../src/app.js";
import { InvalidTransaction, type AppleVerifier, type VerifiedTransaction } from "../src/entitlements.js";
import { applyEvent, type StripeClient, type StripeEvent } from "../src/stripe.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { standing } from "../src/tiers.js";
import { activePlan } from "../src/sync/entitlement.js";
import { purgeDeadUploads } from "../src/retention.js";
import { abandonReservedJob, recordJobUsage, reserveJob, startReservedJob } from "../src/usage.js";

// Port 54450: the other test files use 54321, 54330 to 54433 (see the PORT constants there).
const PORT = 54450;
const DAY = 86400_000;
let pg: EmbeddedPostgres, pool: Pool, cfg: Config;

beforeAll(async () => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-billing-p1-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: PORT, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  cfg = loadConfig({
    DATABASE_URL: `postgres://t:t@localhost:${PORT}/t`,
    OPENROUTER_API_KEY: "x",
    API_KEYS: "skjald:static-key",
    DATA_DIR: path.join(dir, "data"),
    TRIAL_WORDS: "0",
    APPLE_PRODUCT_TIERS: JSON.stringify({ "p.cloud29": "cloud29", "p.cloud59": "cloud59" }),
    STRIPE_SECRET_KEY: "sk_test_x",
    STRIPE_BILLING_LIVE: "true",
    STRIPE_WEBHOOK_SECRET: "whsec_test",
  });
  pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
}, 120_000);

afterAll(async () => {
  await pool?.end().catch(() => {});
  await pg?.stop().catch(() => {});
});

let n = 0;
async function account(): Promise<string> {
  const r = await pool.query<{ id: string }>("INSERT INTO accounts (email) VALUES ($1) RETURNING id", [`p1-${++n}-${randomUUID().slice(0, 6)}@example.com`]);
  return r.rows[0]!.id;
}
interface SubSpec { orig?: Date; start: Date; end: Date; status?: string; willRenew?: boolean; provider?: "apple" | "stripe"; tier?: string }
async function insertSub(accountId: string, o: SubSpec): Promise<string> {
  const id = `${o.provider === "stripe" ? "stripe:sub_" : "orig-"}${randomUUID()}`;
  await pool.query(
    `INSERT INTO subscriptions (account_id, original_transaction_id, product_id, tier_id, status, original_purchase_date, period_start, period_end, will_renew, environment, provider)
     VALUES ($1,$2,'p.x',$3,$4,$5,$6,$7,$8,'production',$9)`,
    [accountId, id, o.tier ?? "personal", o.status ?? "active", o.orig ?? o.start, o.start, o.end, o.willRenew ?? true, o.provider ?? "apple"],
  );
  return id;
}
const words = (accountId: string, w: number, at: Date) =>
  pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial, counted_at) VALUES (gen_random_uuid(), $1, $2, false, $3)", [accountId, w, at]);

describe("A1: the usage window follows the billing period", () => {
  it("restarts the allowance on the day a lapsed subscriber pays again, not on the first purchase's day", async () => {
    // First bought on 5 Sep, lapsed, came back on 17 Nov (Apple keeps the original transaction). Today is 20 Nov.
    const a = await account();
    const now = new Date(Date.UTC(2026, 10, 20, 12));
    await insertSub(a, { orig: new Date(Date.UTC(2026, 8, 5)), start: new Date(Date.UTC(2026, 10, 17)), end: new Date(Date.UTC(2026, 11, 17)) });
    await words(a, 500, new Date(Date.UTC(2026, 10, 10))); // before they returned: the old period's
    await words(a, 300, new Date(Date.UTC(2026, 10, 18))); // since they paid again
    const st = await standing(pool, cfg, a, now);
    expect(st.periodStart!.toISOString()).toBe("2026-11-17T00:00:00.000Z");
    expect(st.periodEnd!.toISOString()).toBe("2026-12-17T00:00:00.000Z");
    expect(st.usedWords).toBe(300);
  });
  it("an ordinary monthly renewal gives the same window as before", async () => {
    const a = await account();
    const now = new Date(Date.UTC(2026, 10, 20, 12));
    await insertSub(a, { orig: new Date(Date.UTC(2026, 8, 5)), start: new Date(Date.UTC(2026, 10, 5)), end: new Date(Date.UTC(2026, 11, 5)) });
    const st = await standing(pool, cfg, a, now);
    expect([st.periodStart!.toISOString(), st.periodEnd!.toISOString()]).toEqual(["2026-11-05T00:00:00.000Z", "2026-12-05T00:00:00.000Z"]);
  });
  it("a yearly period still has monthly allowance windows counted from its own start", async () => {
    const a = await account();
    const now = new Date(Date.UTC(2026, 10, 20, 12));
    await insertSub(a, { orig: new Date(Date.UTC(2025, 0, 1)), start: new Date(Date.UTC(2026, 7, 17)), end: new Date(Date.UTC(2027, 7, 17)) });
    const st = await standing(pool, cfg, a, now);
    expect(st.periodStart!.toISOString()).toBe("2026-11-17T00:00:00.000Z");
  });
});

describe("A2: a late renewal notice does not cut off a paying customer", () => {
  const now = new Date(Date.UTC(2026, 10, 20, 12));
  const planAt = async (a: string) => (await standing(pool, cfg, a, now)).mode;
  it("keeps a renewing subscription for a day after its period ended, on the same window", async () => {
    const a = await account();
    await insertSub(a, { start: new Date(now.getTime() - 31 * DAY - 12 * 3600_000), end: new Date(now.getTime() - 12 * 3600_000) }); // ended 12 h ago, still renewing
    await words(a, 40, new Date(now.getTime() - 5 * DAY));
    const st = await standing(pool, cfg, a, now);
    expect(st.mode).toBe("plan");
    expect(st.usedWords).toBe(40); // the window did not roll over to a fresh allowance
  });
  it("gives up after the tolerance", async () => {
    const a = await account();
    await insertSub(a, { start: new Date(now.getTime() - 34 * DAY), end: new Date(now.getTime() - 3 * DAY) });
    expect(await planAt(a)).toBe("trial");
  });
  it("gives no extra time to a cancelled, expired or refunded subscription", async () => {
    for (const o of [{ willRenew: false }, { status: "expired" }, { status: "revoked" }, { status: "billing_retry" }]) {
      const a = await account();
      await insertSub(a, { start: new Date(now.getTime() - 31 * DAY), end: new Date(now.getTime() - 3600_000), ...o });
      expect(await planAt(a), JSON.stringify(o)).toBe("trial");
    }
  });
  it("counts the words of a job finished inside the tolerance on the plan, not the trial", async () => {
    const a = await account();
    await insertSub(a, { start: new Date(now.getTime() - 31 * DAY), end: new Date(now.getTime() - 3600_000) });
    const job = randomUUID();
    await pool.query("INSERT INTO jobs (id, app_id, account_id, status, request, reserved_words) VALUES ($1,$2,$3,'transcribing','{}',70)", [job, `account:${a}`, a]);
    await recordJobUsage(pool, cfg, { id: job, accountId: a, words: 25, audioSeconds: 10, costUsd: 0 }, now);
    const r = await pool.query("SELECT on_trial FROM usage_words WHERE job_id = $1", [job]);
    expect(r.rows[0].on_trial).toBe(false);
  });
});

// ---- S2: one paid plan at a time ----
const fakeApple: AppleVerifier = {
  async verify(str) {
    let o: { orig: string; product: string; token: string };
    try { o = JSON.parse(str); } catch { throw new InvalidTransaction("bad"); }
    const tx: VerifiedTransaction = {
      originalTransactionId: o.orig, transactionId: `${o.orig}-1`, productId: o.product, bundleId: cfg.APPLE_BUNDLE_ID, environment: "Sandbox",
      expiresAt: new Date(Date.now() + 20 * DAY), originalPurchaseDate: new Date(Date.now() - 10 * DAY), purchaseDate: new Date(Date.now() - 10 * DAY), revoked: false, appAccountToken: o.token,
    };
    return tx;
  },
  async verifyNotification() { throw new InvalidTransaction("unused"); },
};
const checkoutCalls: string[] = [];
const fakeStripe = {
  createCustomer: async (id: string) => (checkoutCalls.push("customer"), `cus_${id}`),
  priceIdForLookupKey: async () => "price_x",
  createCheckout: async () => (checkoutCalls.push("checkout"), "https://checkout.stripe.test/c/1"),
} as unknown as StripeClient;
const app = () => createApp(pool, cfg, { apple: fakeApple, stripe: fakeStripe });
const signedIn = async () => {
  const id = await account();
  const token = await createSession(pool, cfg, id, { platform: "ios", appVersion: "1.0" }, new Date());
  const tok = (await pool.query("SELECT app_account_token FROM accounts WHERE id = $1", [id])).rows[0].app_account_token as string;
  return { id, tok, h: { "content-type": "application/json", "x-skjald-client": "ios/1.0", authorization: `Bearer ${token}` } };
};
const live = { start: new Date(Date.now() - 5 * DAY), end: new Date(Date.now() + 25 * DAY) };

describe("S2: a second active subscription is refused", () => {
  it("card checkout answers 409 already_subscribed while an App Store plan is live, and starts when there is none", async () => {
    const u = await signedIn();
    await insertSub(u.id, { ...live, provider: "apple" });
    const r = await app().request("/v1/billing/checkout", { method: "POST", headers: u.h, body: JSON.stringify({ tier: "cloud29" }) });
    expect(r.status).toBe(409);
    expect(await r.json()).toMatchObject({ code: "already_subscribed", source: "apple" });
    expect(checkoutCalls).not.toContain("checkout");
    const v = await signedIn();
    expect((await app().request("/v1/billing/checkout", { method: "POST", headers: v.h, body: JSON.stringify({ tier: "cloud29" }) })).status).toBe(200);
  });
  it("card checkout is refused while a card plan is live, but not once it has expired or been refunded", async () => {
    const u = await signedIn();
    const sid = await insertSub(u.id, { ...live, provider: "stripe" });
    const ask = () => app().request("/v1/billing/checkout", { method: "POST", headers: u.h, body: JSON.stringify({ tier: "cloud59" }) });
    expect((await ask()).status).toBe(409);
    await pool.query("UPDATE subscriptions SET status = 'revoked' WHERE original_transaction_id = $1", [sid]);
    expect((await ask()).status).toBe(200);
  });
  it("an App Store transaction already paid for is bound even while a card plan is live: effective plan is the highest rank, not the sum, and it is logged", async () => {
    const u = await signedIn();
    await insertSub(u.id, { ...live, provider: "stripe", tier: "cloud29" });
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const logSpy = vi.spyOn(console, "log").mockImplementation(() => {});
    const put = (orig: string, product: string) => app().request("/v1/entitlements/apple", { method: "PUT", headers: u.h, body: JSON.stringify({ signedTransaction: JSON.stringify({ orig, product, token: u.tok }) }) });
    const r = await put("orig-second", "p.cloud59");
    const logged = [...warn.mock.calls, ...logSpy.mock.calls].map((c) => String(c[0])).filter((l) => l.includes("double_subscription"));
    warn.mockRestore();
    logSpy.mockRestore();
    expect(r.status).toBe(200);
    expect((await pool.query("SELECT account_id FROM subscriptions WHERE original_transaction_id = 'orig-second'")).rows[0].account_id).toBe(u.id);
    expect(logged).toHaveLength(1);
    expect(logged[0]).toContain("otherProvider");
    const st = await standing(pool, cfg, u.id, new Date());
    expect(st.tier?.id).toBe("cloud59");
    expect(st.limitWords).toBe(st.tier!.wordsPerPeriod); // not 29 + 59 added together
    // A restore of the same transaction is fine too.
    expect((await put("orig-second", "p.cloud59")).status).toBe(200);
  });
});

// ---- S3: refunds and disputes end card access ----
describe("S3: a Stripe refund or dispute ends access", () => {
  const sec = (d: Date) => Math.floor(d.getTime() / 1000);
  const cancelled: string[] = [];
  const charges: Record<string, { id: string; customer: string; created: number }> = {};
  const canceller = { cancelSubscription: async (id: string) => void cancelled.push(id), getCharge: async (id: string) => charges[id]! } as unknown as Parameters<typeof applyEvent>[3];
  const ev = (type: string, object: Record<string, unknown>): StripeEvent => ({ id: `evt_${randomUUID()}`, type, created: sec(new Date()), data: { object } });
  async function cardUser() {
    const id = await account();
    const customer = `cus_${randomUUID().slice(0, 8)}`;
    await pool.query("UPDATE accounts SET stripe_customer_id = $2 WHERE id = $1", [id, customer]);
    const orig = await insertSub(id, { ...live, provider: "stripe" });
    return { id, customer, orig, chargeAt: sec(live.start) };
  }
  const plan = async (id: string) => (await standing(pool, cfg, id, new Date())).mode;

  it("a full refund of the subscription payment ends access at once and cancels the Stripe subscription", async () => {
    const u = await cardUser();
    expect(await plan(u.id)).toBe("plan");
    const out = await applyEvent(pool, cfg, ev("charge.refunded", { id: "ch_1", customer: u.customer, created: u.chargeAt, refunded: true, payment_intent: "pi_sub1" }), canceller);
    expect(out).toBe("subscription_ended");
    expect(cancelled).toContain(u.orig.replace("stripe:", ""));
    expect(await plan(u.id)).toBe("trial");
    expect((await pool.query("SELECT status, will_renew FROM subscriptions WHERE original_transaction_id = $1", [u.orig])).rows[0]).toEqual({ status: "revoked", will_renew: false });
  });
  it("a partial refund changes nothing, and neither does a refund of an old invoice", async () => {
    const u = await cardUser();
    expect(await applyEvent(pool, cfg, ev("charge.refunded", { id: "ch_2", customer: u.customer, created: u.chargeAt, refunded: false, payment_intent: "pi_x" }), canceller)).toBe("ignored");
    expect(await applyEvent(pool, cfg, ev("charge.refunded", { id: "ch_3", customer: u.customer, created: sec(new Date(Date.now() - 90 * DAY)), refunded: true, payment_intent: "pi_old" }), canceller)).toBe("ignored");
    expect(await plan(u.id)).toBe("plan");
  });
  it("a dispute ends access too (the charge is looked up, a dispute names no customer)", async () => {
    const u = await cardUser();
    charges.ch_d = { id: "ch_d", customer: u.customer, created: u.chargeAt };
    const out = await applyEvent(pool, cfg, ev("charge.dispute.created", { id: "dp_1", charge: "ch_d", payment_intent: "pi_d" }), canceller);
    expect(out).toBe("subscription_ended");
    expect(await plan(u.id)).toBe("trial");
  });
  it("is idempotent per event, and a Stripe failure rolls the whole event back so Stripe retries it", async () => {
    const u = await cardUser();
    const e = ev("charge.refunded", { id: "ch_4", customer: u.customer, created: u.chargeAt, refunded: true, payment_intent: "pi_4" });
    const failing = { cancelSubscription: async () => { throw new Error("stripe down"); }, getCharge: async () => ({}) } as unknown as Parameters<typeof applyEvent>[3];
    await expect(applyEvent(pool, cfg, e, failing)).rejects.toThrow("stripe down");
    expect(await plan(u.id)).toBe("plan"); // nothing was recorded
    expect(await applyEvent(pool, cfg, e, canceller)).toBe("subscription_ended");
    expect(await applyEvent(pool, cfg, e, canceller)).toBe("duplicate");
  });
});

// ---- S3b: no Stripe call while a transaction is open ----
describe("S3b: the Stripe cancel is made outside any transaction", () => {
  const sec = (d: Date) => Math.floor(d.getTime() / 1000);
  async function cardUser() {
    const id = await account();
    const customer = `cus_${randomUUID().slice(0, 8)}`;
    await pool.query("UPDATE accounts SET stripe_customer_id = $2 WHERE id = $1", [id, customer]);
    const orig = await insertSub(id, { ...live, provider: "stripe" });
    return { id, customer, orig };
  }
  const refund = (customer: string): StripeEvent => ({ id: `evt_${randomUUID()}`, type: "charge.refunded", created: sec(new Date()), data: { object: { id: "ch_o", customer, created: sec(live.start), refunded: true, payment_intent: `pi_${randomUUID()}` } } });
  const status = async (orig: string) => (await pool.query("SELECT status FROM subscriptions WHERE original_transaction_id = $1", [orig])).rows[0].status;

  it("during the cancel call the subscription row is unlocked and the pool has its only connection free; the row is revoked afterwards", async () => {
    const u = await cardUser();
    const one = new pgDriver.Pool({ connectionString: cfg.DATABASE_URL, max: 1 });
    const seen: string[] = [];
    try {
      const stripe = {
        getCharge: async () => ({}),
        cancelSubscription: async (id: string) => {
          // A row lock held by the webhook would make NOWAIT fail; a held pool client would make this query hang (pool of one).
          const r = await one.query("SELECT 1 FROM subscriptions WHERE original_transaction_id = $1 FOR UPDATE NOWAIT", [`stripe:${id}`]);
          expect(r.rowCount).toBe(1);
          seen.push(`${id}:${await status(`stripe:${id}`)}`);
        },
      } as unknown as Parameters<typeof applyEvent>[3];
      const r = await Promise.race([applyEvent(one as unknown as Pool, cfg, refund(u.customer), stripe), new Promise<never>((_, rej) => setTimeout(() => rej(new Error("hung")), 10_000))]);
      expect(r).toBe("subscription_ended");
      expect(seen).toEqual([`${u.orig.replace("stripe:", "")}:active`]); // cancelled while still active, revoked only after
      expect(await status(u.orig)).toBe("revoked");
    } finally {
      await one.end().catch(() => {});
    }
  });
  it("a Stripe failure fails the event with access untouched and nothing recorded; the retry succeeds and a replay is a duplicate", async () => {
    const u = await cardUser();
    const e = refund(u.customer);
    let calls = 0;
    const flaky = { getCharge: async () => ({}), cancelSubscription: async () => { if (calls++ === 0) throw new Error("stripe down"); } } as unknown as Parameters<typeof applyEvent>[3];
    await expect(applyEvent(pool, cfg, e, flaky)).rejects.toThrow("stripe down");
    expect(await status(u.orig)).toBe("active");
    expect((await pool.query("SELECT 1 FROM stripe_events WHERE id = $1", [e.id])).rowCount).toBe(0);
    expect(await applyEvent(pool, cfg, e, flaky)).toBe("subscription_ended");
    expect(await status(u.orig)).toBe("revoked");
    expect(await applyEvent(pool, cfg, e, flaky)).toBe("duplicate");
    expect(calls).toBe(2); // the replay did not call Stripe again
  });
  it("Stripe already cancelled (404) counts as done", async () => {
    const u = await cardUser();
    const { StripeError } = await import("../src/stripe.js");
    const gone = { getCharge: async () => ({}), cancelSubscription: async () => { throw new StripeError("gone", 404); } } as unknown as Parameters<typeof applyEvent>[3];
    expect(await applyEvent(pool, cfg, refund(u.customer), gone)).toBe("subscription_ended");
    expect(await status(u.orig)).toBe("revoked");
  });
  it("a refund of a top-up's charge cancels nothing, and a subscription that appears after the cancel step is not revoked uncancelled", async () => {
    const u = await cardUser();
    const pi = `pi_${randomUUID()}`;
    await pool.query("INSERT INTO topups (id, account_id, hours, words, payment_intent) VALUES ($1,$2,1,100,$3)", [`cs_${randomUUID()}`, u.id, pi]);
    const cancelled: string[] = [];
    const stripe = { getCharge: async () => ({}), cancelSubscription: async (id: string) => void cancelled.push(id) } as unknown as Parameters<typeof applyEvent>[3];
    const e = refund(u.customer);
    (e.data.object as { payment_intent: string }).payment_intent = pi;
    await applyEvent(pool, cfg, e, stripe);
    expect(cancelled).toEqual([]);
    expect(await status(u.orig)).toBe("active");
    // a second live subscription that shows up between the cancel step and the transaction
    const late: string[] = [];
    const racing = { getCharge: async () => ({}), cancelSubscription: async (id: string) => { late.push(id); if (late.length === 1) await insertSub(u.id, { ...live, provider: "stripe" }); } } as unknown as Parameters<typeof applyEvent>[3];
    const e2 = refund(u.customer);
    await expect(applyEvent(pool, cfg, e2, racing)).rejects.toThrow("was not cancelled");
    expect((await pool.query("SELECT count(*)::int AS n FROM subscriptions WHERE account_id = $1 AND status = 'active'", [u.id])).rows[0].n).toBe(2);
    expect(await applyEvent(pool, cfg, e2, racing)).toBe("subscription_ended"); // the retry cancels both
  });
});

// ---- Reservation before the upload ----
describe("quota reservation is atomic and made before the upload", () => {
  const ask = (a: string, id = randomUUID()) => reserveJob(pool, cfg, { id, appId: `account:${a}`, installId: null, accountId: a, audioSeconds: 60, instanceId: "i1" }); // 60 s = 150 words by default
  async function planWith(words: number) {
    const a = await account();
    await insertSub(a, { ...live, tier: "cloud29" });
    await pool.query("UPDATE tiers SET words_per_period = $2 WHERE id = $1", ["cloud29", words]);
    return a;
  }
  it("of N parallel uploads that each fit alone, only as many as fit together are admitted", async () => {
    const a = await planWith(400); // 150 words each: two fit, the third does not
    try {
      const r = await Promise.all(Array.from({ length: 6 }, () => ask(a)));
      expect(r.filter((d) => d.ok)).toHaveLength(2);
      expect(r.filter((d) => !d.ok).every((d) => !d.ok && d.code === "quota_exceeded")).toBe(true);
      const held = await pool.query("SELECT count(*)::int AS n, sum(reserved_words)::int AS w FROM jobs WHERE account_id = $1 AND status = 'receiving'", [a]);
      expect(held.rows[0]).toEqual({ n: 2, w: 300 });
    } finally {
      await pool.query("UPDATE tiers SET words_per_period = 36000 WHERE id = 'cloud29'");
    }
  });
  it("more parallel reservations than the pool holds do not hang: the check runs on the locked connection", async () => {
    const a = await planWith(400);
    // A pool of 3 connections and 12 simultaneous reservations: if the check asked the pool for a second connection while the first is held, all 3 would wait for a 4th for ever.
    const limited = new pgDriver.Pool({ connectionString: cfg.DATABASE_URL, max: 3 });
    try {
      const r = await Promise.race([
        Promise.all(Array.from({ length: 12 }, () => reserveJob(limited, cfg, { id: randomUUID(), appId: `account:${a}`, installId: null, accountId: a, audioSeconds: 60, instanceId: "i1" }))),
        new Promise<never>((_, rej) => setTimeout(() => rej(new Error("reservations hung on a small pool")), 15_000)),
      ]);
      expect(r.filter((d) => d.ok)).toHaveLength(2);
    } finally {
      await limited.end().catch(() => {});
      await pool.query("UPDATE tiers SET words_per_period = 36000 WHERE id = 'cloud29'");
    }
  });
  it("a refused one leaves no row, an abandoned upload gives its words back, a finished upload becomes a queued job", async () => {
    const a = await planWith(200);
    try {
      const first = randomUUID();
      expect((await ask(a, first)).ok).toBe(true);
      expect((await ask(a)).ok).toBe(false);
      expect((await pool.query("SELECT count(*)::int AS n FROM jobs WHERE account_id = $1", [a])).rows[0].n).toBe(1);
      await abandonReservedJob(pool, first);
      expect((await pool.query("SELECT count(*)::int AS n FROM jobs WHERE account_id = $1", [a])).rows[0].n).toBe(0);
      const second = randomUUID();
      expect((await ask(a, second)).ok).toBe(true);
      await startReservedJob(pool, second, { source: "mac" }, "/tmp/x/upload");
      const j = (await pool.query("SELECT status, reserved_words, audio_path, request FROM jobs WHERE id = $1", [second])).rows[0];
      expect(j).toEqual({ status: "queued", reserved_words: 150, audio_path: "/tmp/x/upload", request: { source: "mac" } });
      expect((await ask(a)).ok).toBe(false); // the queued job still holds its words
    } finally {
      await pool.query("UPDATE tiers SET words_per_period = 36000 WHERE id = 'cloud29'");
    }
  });
  it("an upload that died long ago holds nothing", async () => {
    const a = await planWith(200);
    try {
      const old = randomUUID();
      expect((await ask(a, old)).ok).toBe(true);
      await pool.query("UPDATE jobs SET created_at = now() - interval '2 hours' WHERE id = $1", [old]);
      expect((await ask(a)).ok).toBe(true);
    } finally {
      await pool.query("UPDATE tiers SET words_per_period = 36000 WHERE id = 'cloud29'");
    }
  });
});

// ---- Review follow-ups ----
describe("review follow-ups", () => {
  const sec = (d: Date) => Math.floor(d.getTime() / 1000);
  it("startReservedJob says whether the reservation was still there", async () => {
    const a = await account();
    await insertSub(a, { ...live, tier: "cloud29" });
    const id = randomUUID();
    expect((await reserveJob(pool, cfg, { id, appId: `account:${a}`, installId: null, accountId: a, audioSeconds: 60, instanceId: "i1" })).ok).toBe(true);
    await abandonReservedJob(pool, id);
    expect(await startReservedJob(pool, id, {}, "/tmp/x")).toBe(false);
    const id2 = randomUUID();
    await reserveJob(pool, cfg, { id: id2, appId: `account:${a}`, installId: null, accountId: a, audioSeconds: 60, instanceId: "i1" });
    expect(await startReservedJob(pool, id2, {}, "/tmp/x")).toBe(true);
    expect(await startReservedJob(pool, id2, {}, "/tmp/x")).toBe(false);
  });
  it("sync access follows the same 48 h renewal tolerance as billing (only for a renewing active plan)", async () => {
    const late = { start: new Date(Date.now() - 31 * DAY), end: new Date(Date.now() - 3600_000) };
    const a = await account();
    await insertSub(a, { ...late, willRenew: true });
    expect((await activePlan(pool, a, new Date()))?.tierId).toBe("personal");
    const b = await account();
    await insertSub(b, { ...late, willRenew: false });
    expect(await activePlan(pool, b, new Date())).toBeNull();
    const c = await account();
    await insertSub(c, { start: new Date(Date.now() - 34 * DAY), end: new Date(Date.now() - 3 * DAY), willRenew: true });
    expect(await activePlan(pool, c, new Date())).toBeNull();
  });
  it("a subscription update created before a refund but delivered after it cannot bring the plan back", async () => {
    const id = await account();
    const customer = `cus_${randomUUID().slice(0, 8)}`;
    await pool.query("UPDATE accounts SET stripe_customer_id = $2 WHERE id = $1", [id, customer]);
    const orig = await insertSub(id, { ...live, provider: "stripe" });
    const subId = orig.replace("stripe:", "");
    const cfg2 = { ...cfg, STRIPE_PRICE_TIERS: JSON.stringify({ lk: "personal" }) } as Config;
    const early = sec(new Date(Date.now() - 60_000));
    const canceller = { cancelSubscription: async () => {}, getCharge: async () => ({}) } as unknown as Parameters<typeof applyEvent>[3];
    const refund: StripeEvent = { id: `evt_${randomUUID()}`, type: "charge.refunded", created: sec(new Date()), data: { object: { id: "ch_r", customer, created: sec(live.start), refunded: true, payment_intent: "pi_r" } } };
    expect(await applyEvent(pool, cfg2, refund, canceller)).toBe("subscription_ended");
    const update: StripeEvent = { id: `evt_${randomUUID()}`, type: "customer.subscription.updated", created: early, data: { object: { id: subId, customer, status: "active", metadata: { accountId: id }, items: { data: [{ current_period_start: sec(live.start), current_period_end: sec(live.end), price: { lookup_key: "lk" } }] } } } };
    await applyEvent(pool, cfg2, update, canceller);
    expect((await pool.query("SELECT status FROM subscriptions WHERE original_transaction_id = $1", [orig])).rows[0].status).toBe("revoked");
  });
  it("a dispute's charge is looked up before a connection is held (a pool of one does not hang)", async () => {
    const id = await account();
    const customer = `cus_${randomUUID().slice(0, 8)}`;
    await pool.query("UPDATE accounts SET stripe_customer_id = $2 WHERE id = $1", [id, customer]);
    await insertSub(id, { ...live, provider: "stripe" });
    const one = new pgDriver.Pool({ connectionString: cfg.DATABASE_URL, max: 1 });
    try {
      // The lookup needs the pool itself: inside the transaction (holding the only client) it would wait for ever.
      const stripe = { cancelSubscription: async () => {}, getCharge: async () => { await one.query("SELECT 1"); return { id: "ch_z", customer, created: sec(live.start) }; } } as unknown as Parameters<typeof applyEvent>[3];
      const ev: StripeEvent = { id: `evt_${randomUUID()}`, type: "charge.dispute.created", created: sec(new Date()), data: { object: { id: "dp_z", charge: "ch_z" } } };
      const r = await Promise.race([applyEvent(one as unknown as Pool, cfg, ev, stripe), new Promise<never>((_, rej) => setTimeout(() => rej(new Error("hung")), 10_000))]);
      expect(r).toBe("subscription_ended");
    } finally {
      await one.end().catch(() => {});
    }
  });
  it("a receiving row older than an hour is deleted with its upload directory; a fresh one stays", async () => {
    const a = await account();
    const old = randomUUID(), fresh = randomUUID();
    for (const id of [old, fresh]) await pool.query("INSERT INTO jobs (id, app_id, account_id, est_seconds, reserved_words, request, status, locked_by) VALUES ($1,$2,$3,60,150,'{}','receiving','i1')", [id, `account:${a}`, a]);
    await pool.query("UPDATE jobs SET created_at = now() - interval '2 hours' WHERE id = $1", [old]);
    const { mkdir, stat } = await import("node:fs/promises");
    await mkdir(path.join(cfg.DATA_DIR, old), { recursive: true });
    await mkdir(path.join(cfg.DATA_DIR, fresh), { recursive: true });
    expect(await purgeDeadUploads(pool, cfg)).toBeGreaterThanOrEqual(1);
    expect((await pool.query("SELECT id FROM jobs WHERE id = ANY($1::uuid[])", [[old, fresh]])).rows.map((r) => r.id)).toEqual([fresh]);
    await expect(stat(path.join(cfg.DATA_DIR, old))).rejects.toThrow();
    await expect(stat(path.join(cfg.DATA_DIR, fresh))).resolves.toBeTruthy();
  });
});
