import { afterAll, beforeAll, describe, expect, it } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createPool, MIGRATIONS, type Pool } from "../src/db.js";

// Port 54395: the other test files use 54321, 54330/54331/54351/54377/54380, 54390, 54401 to 54405 and 54410.
let pg: EmbeddedPostgres;
let pool: Pool;

const RENAME = 201;
const ENTRY = 205; // adds the entry tier: this test pins the tiers as they are before it
const LIMITS = 206; // lowers the paid tiers' limits by id, so it needs the rename first: this test pins the limits before it
const CARD_TIERS = 207; // adds Cloud 29 and Cloud 59 and re-ranks by id, so it needs the rename first: this test pins the tiers before it
const LADDER = 211; // adds Cloud 39 and Cloud 79, re-ranks by id and moves the trial to 27,000 words, so it needs 207 and 210 first
const UNLIMITED = 210; // adds Cloud Unlimited and re-ranks Pro and Enterprise by id, so it needs 207 first: this test pins the tiers before it

beforeAll(async () => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-tiers-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: 54395, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  pool = createPool("postgres://t:t@localhost:54395/t");
  // A database as it is before the rename: every other step is applied, the rename is not.
  for (const m of MIGRATIONS.filter((x) => x.version !== RENAME && x.version !== ENTRY && x.version !== LIMITS && x.version !== CARD_TIERS && x.version !== UNLIMITED && x.version !== LADDER)) await pool.query(m.sql);
}, 120_000);

afterAll(async () => {
  await pool?.end().catch(() => {});
  await pg?.stop().catch(() => {});
});

async function subscribe(tier: string, orig: string) {
  const a = await pool.query<{ id: string }>("INSERT INTO accounts (email) VALUES ($1) RETURNING id", [`${orig}@example.com`]);
  await pool.query(
    `INSERT INTO subscriptions (account_id, original_transaction_id, product_id, tier_id, status,
       original_purchase_date, period_start, period_end, environment)
     VALUES ($1, $2, 'x', $3, 'active', now(), now(), now() + interval '30 days', 'sandbox')`,
    [a.rows[0].id, orig, tier],
  );
}

describe("migration 201, naming the paid tiers after the products", () => {
  it("moves existing subscriptions to the renamed tiers and keeps the foreign key", async () => {
    await subscribe("starter", "orig-personal");
    await subscribe("plus", "orig-business");
    await subscribe("pro", "orig-pro");

    const rename = MIGRATIONS.find((m) => m.version === RENAME)!;
    await pool.query(rename.sql);

    const tiers = await pool.query("SELECT id, name, words_per_period, rank FROM tiers ORDER BY rank");
    expect(tiers.rows).toEqual([
      { id: "trial", name: "Trial", words_per_period: 10000, rank: 0 },
      { id: "personal", name: "Personal Cloud", words_per_period: 100000, rank: 1 },
      { id: "business", name: "Business", words_per_period: 300000, rank: 2 },
      { id: "pro", name: "Pro", words_per_period: 1000000, rank: 3 },
      { id: "enterprise", name: "Enterprise", words_per_period: 5000000, rank: 4 },
    ]);

    const subs = await pool.query("SELECT original_transaction_id AS orig, tier_id FROM subscriptions ORDER BY original_transaction_id");
    expect(subs.rows).toEqual([
      { orig: "orig-business", tier_id: "business" },
      { orig: "orig-personal", tier_id: "personal" },
      { orig: "orig-pro", tier_id: "pro" },
    ]);

    // The tier a subscription points at must still exist.
    await expect(subscribe("starter", "orig-old-id")).rejects.toThrow(/foreign key|violates/i);
  });
});
