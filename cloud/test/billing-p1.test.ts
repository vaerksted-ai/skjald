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
