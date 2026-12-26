import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";

vi.setConfig({ testTimeout: 60_000 });
import EmbeddedPostgres from "embedded-postgres";
import { randomUUID } from "node:crypto";
import { mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { standing } from "../src/tiers.js";
import { recordJobUsage } from "../src/usage.js";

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
