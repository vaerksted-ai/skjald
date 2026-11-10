import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { mkdtemp } from "node:fs/promises";
import { randomUUID } from "node:crypto";
import os from "node:os";
import path from "node:path";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { isEnterpriseEmail, standing } from "../src/tiers.js";

vi.setConfig({ testTimeout: 60_000 });

// Port 54396: the other test files use 54321, 54330/54331/54351/54377/54380, 54390, 54395, 54401 to 54405 and 54410.
let pg: EmbeddedPostgres;
let pool: Pool;
let cfg: Config;
const NOW = new Date("2026-10-15T12:00:00Z");

beforeAll(async () => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-enterprise-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: 54396, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  pool = createPool("postgres://t:t@localhost:54396/t");
  await migrate(pool);
  cfg = loadConfig({ DATABASE_URL: "postgres://t:t@localhost:54396/t", OPENROUTER_API_KEY: "x", API_KEYS: "k" });
}, 120_000);

afterAll(async () => {
  await pool?.end().catch(() => {});
  await pg?.stop().catch(() => {});
});

const account = async (email: string) => (await pool.query<{ id: string }>("INSERT INTO accounts (email) VALUES ($1) RETURNING id", [email])).rows[0]!.id;

describe("isEnterpriseEmail", () => {
  it("matches the exact domain, in any case, and nothing that only looks like it", () => {
    expect(isEnterpriseEmail(cfg, "sebastian@meshfirm.com")).toBe(true);
    expect(isEnterpriseEmail(cfg, "Sebastian@MeshFirm.COM")).toBe(true);
    expect(isEnterpriseEmail(cfg, "a@notmeshfirm.com")).toBe(false);
    expect(isEnterpriseEmail(cfg, "a@meshfirm.com.evil.com")).toBe(false);
    expect(isEnterpriseEmail(cfg, "a@sub.meshfirm.com")).toBe(false);
    expect(isEnterpriseEmail(cfg, "meshfirm.com")).toBe(false);
    expect(isEnterpriseEmail(cfg, null)).toBe(false);
  });
});

describe("standing for an Enterprise account", () => {
  it("is on the Enterprise tier with no subscription and the month's window", async () => {
    const st = await standing(pool, cfg, await account("a@meshfirm.com"), NOW);
    expect(st.mode).toBe("plan");
    expect(st.tier?.id).toBe("enterprise");
    expect(st.subscription).toBeNull();
    expect(st.trialWordsLeft).toBeNull();
    expect(st.periodStart?.toISOString()).toBe("2026-10-01T00:00:00.000Z");
    expect(st.periodEnd?.toISOString()).toBe("2026-11-01T00:00:00.000Z");
    expect(st.limitWords).toBeGreaterThan(1_000_000);
  });

  it("counts this month's words, trial-flagged or not, and not last month's", async () => {
    const id = await account("b@meshfirm.com");
    const job = async (words: number, at: string, onTrial: boolean) => {
      await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial, counted_at) VALUES ($1,$2,$3,$4,$5)", [randomUUID(), id, words, onTrial, at]);
    };
    await job(300, "2026-10-03T00:00:00Z", true);
    await job(200, "2026-10-09T00:00:00Z", false);
    await job(9999, "2026-09-30T23:00:00Z", false);
    expect((await standing(pool, cfg, id, NOW)).usedWords).toBe(500);
  });

  it("leaves everyone else on the trial", async () => {
    for (const email of ["c@example.com", "d@notmeshfirm.com", "e@meshfirm.com.evil.com"]) {
      const st = await standing(pool, cfg, await account(email), NOW);
      expect(st.mode, email).toBe("trial");
      expect(st.tier, email).toBeNull();
    }
  });

  it("can be switched off by emptying the list", async () => {
    const off = { ...cfg, ENTERPRISE_EMAIL_DOMAINS: "" };
    const st = await standing(pool, off, await account("f@meshfirm.com"), NOW);
    expect(st.mode).toBe("trial");
  });
});

describe("standing for an organization contract", () => {
  const org = async (domain: string, pool_words: number, extra = "") => {
    const id = (await pool.query("INSERT INTO organizations (name, pool_words, contract_start) VALUES ($1,$2,'2026-01-01') RETURNING id", [domain, pool_words])).rows[0].id;
    await pool.query("INSERT INTO organization_domains (domain, org_id) VALUES ($1,$2)", [domain, id]);
    if (extra) await pool.query(extra, [id]);
    return id as string;
  };
  const used = (id: string, words: number) => pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial, counted_at) VALUES ($1,$2,$3,false,'2026-10-05T00:00:00Z')", [randomUUID(), id, words]);

  it("shares one pool across every member", async () => {
    await org("acme.test", 1000);
    const a = await account("a@acme.test");
    const b = await account("b@acme.test");
    await used(a, 300);
    await used(b, 400);
    const st = await standing(pool, cfg, a, NOW);
    expect(st.organization?.name).toBe("acme.test");
    expect(st.limitWords).toBe(1000);
    expect(st.usedWords).toBe(700);
  });

  it("falls back to the trial when suspended or past its end", async () => {
    const id = await org("old.test", 1000, "UPDATE organizations SET contract_end = '2026-06-01' WHERE id = $1");
    expect((await standing(pool, cfg, await account("x@old.test"), NOW)).mode).toBe("trial");
    const id2 = await org("paused.test", 1000, "UPDATE organizations SET status = 'suspended' WHERE id = $1");
    expect((await standing(pool, cfg, await account("x@paused.test"), NOW)).organization).toBeUndefined();
    expect(id && id2).toBeTruthy();
  });

  it("does not match lookalike domains", async () => {
    await org("real.test", 1000);
    expect((await standing(pool, cfg, await account("x@real.test.evil.com"), NOW)).mode).toBe("trial");
    expect((await standing(pool, cfg, await account("x@sub.real.test"), NOW)).mode).toBe("trial");
  });
});
