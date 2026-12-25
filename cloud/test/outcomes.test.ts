import { afterAll, beforeAll, describe, expect, it } from "vitest";
import type EmbeddedPostgres from "embedded-postgres";
import type { Config } from "../src/config.js";
import type { Pool } from "../src/db.js";
import { OpenRouter } from "../src/openrouter.js";
import { registerOutcomeRoutes } from "../src/routes/outcomes.js";
import { bareApp, newAccount, startDb } from "./helpers-s5.js";

let pg: EmbeddedPostgres, pool: Pool, cfg: Config, app: ReturnType<typeof bareApp>, account: string;
const sent: Array<{ url: string; body: string }> = [];
let chatFails = false;
let cost = 0.02;

const fakeFetch = (async (url: string | URL | Request, init?: RequestInit) => {
  sent.push({ url: String(url), body: String(init!.body) });
  if (chatFails) return new Response("nope", { status: 400 });
  return Response.json({
    choices: [{ message: { content: JSON.stringify({ summary: "Short.", decisions: [{ t: 0, text: "Go" }], actions: [{ t: 30, text: "Ship", owner: "Anna" }] }) } }],
    usage: { cost },
  });
}) as typeof fetch;

beforeAll(async () => {
  ({ pg, pool, cfg } = await startDb());
  app = bareApp((a, ctx) => registerOutcomeRoutes(a, ctx, { or: new OpenRouter(cfg, fakeFetch) }), pool, cfg);
  account = await newAccount(pool);
}, 120_000);
afterAll(async () => {
  await pool?.end();
  await pg?.stop();
});

const post = (body: unknown, acct: string | null = account) =>
  app.request("/v1/outcomes", { method: "POST", headers: { "content-type": "application/json", ...(acct ? { "x-test-account": acct } : {}) }, body: JSON.stringify(body) });
const lines = [
  { start: 0, speaker: "Anna", text: "We will ship on Friday" },
  { start: 12.5, speaker: null, text: "Agreed" },
];

describe("POST /v1/outcomes", () => {
  it("asks OpenRouter for zero retention, no fallbacks and only the listed providers", async () => {
    sent.length = 0;
    expect((await post({ transcript: lines })).status).toBe(200);
    expect(JSON.parse(sent[0]!.body).provider).toEqual({
      zdr: true,
      data_collection: "deny",
      allow_fallbacks: false,
      only: ["anthropic", "google-vertex", "amazon-bedrock"],
    });
  });

  it("returns topic groups and derives the flat summary from them", async () => {
    const { parseOutcome } = await import("../src/outcome.js");
    const o = parseOutcome(
      JSON.stringify({
        sections: [
          { heading: " Direction ", items: [{ t: 130, text: "Build a studio." }, { t: null, text: "Buy, not build." }, { text: " " }] },
          { heading: "Empty", items: [] },
        ],
        decisions: [],
        actions: [],
      }),
    );
    expect(o.sections).toEqual([{ heading: "Direction", items: [{ t: 130, text: "Build a studio." }, { t: null, text: "Buy, not build." }] }]);
    expect(o.summary).toBe("Build a studio. Buy, not build.");
    // A model that ignores the grouping still gives a paragraph, and no `sections` key.
    const flat = parseOutcome(JSON.stringify({ summary: "Short.", decisions: [], actions: [] }));
    expect(flat.summary).toBe("Short.");
    expect("sections" in flat).toBe(false);
  });

  it("writes an outcome in a job's shape and renders speakers into the prompt", async () => {
    sent.length = 0;
    const res = await post({ transcript: lines, summaryLanguage: "da" });
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ outcome: { summary: "Short.", decisions: [{ t: 0, text: "Go", owner: null }], actions: [{ t: null, text: "Ship", owner: "Anna" }] } });
    const prompt = JSON.parse(sent[0]!.body).messages[1].content as string;
    expect(prompt).toContain("Language: da");
    expect(prompt).toContain("[00:00] Anna: We will ship on Friday");
    expect(prompt).toContain("[00:12] Agreed");
  });

  it("adds its cost to the daily cost row", async () => {
    const before = Number((await pool.query("SELECT coalesce(sum(usd),0) AS s FROM daily_cost")).rows[0].s);
    await post({ transcript: lines });
    const after = Number((await pool.query("SELECT coalesce(sum(usd),0) AS s FROM daily_cost")).rows[0].s);
    expect(after - before).toBeCloseTo(0.02, 5);
  });

  it("rejects a bad body and too many words", async () => {
    expect((await post({ transcript: [] })).status).toBe(400);
    expect((await post({ nope: 1 })).status).toBe(400);
    expect((await post({ transcript: [{ start: 0, speaker: null, text: "w ".repeat(51) }] })).status).toBe(413);
  });

  it("limits an account per UTC day (429 rate_limited + Retry-After) and refunds a failed write", async () => {
    const a = await newAccount(pool);
    for (let i = 0; i < 3; i++) expect((await post({ transcript: lines }, a)).status).toBe(200);
    const res = await post({ transcript: lines }, a);
    expect(res.status).toBe(429);
    expect((await res.json()).code).toBe("rate_limited");
    expect(Number(res.headers.get("retry-after"))).toBeGreaterThan(0);
    expect((await pool.query("SELECT count FROM outcome_rewrites WHERE account_id=$1", [a])).rows[0].count).toBe(3);
    // another account is unaffected (a fresh one: the shared test account has used its own three by now)
    expect((await post({ transcript: lines }, await newAccount(pool))).status).toBe(200);
    // upstream failure gives the rewrite back
    const b = await newAccount(pool);
    chatFails = true;
    expect((await post({ transcript: lines }, b)).status).toBe(502);
    chatFails = false;
    expect((await pool.query("SELECT count FROM outcome_rewrites WHERE account_id=$1", [b])).rows[0].count).toBe(0);
  });

  it("is atomic under concurrency", async () => {
    const a = await newAccount(pool);
    const rs = await Promise.all(Array.from({ length: 8 }, () => post({ transcript: lines }, a)));
    expect(rs.filter((r) => r.status === 200)).toHaveLength(3);
    expect(rs.filter((r) => r.status === 429)).toHaveLength(5);
  });

  it("allows a static key with no per-account limit", async () => {
    for (let i = 0; i < 5; i++) expect((await post({ transcript: lines }, null)).status).toBe(200);
  });

  it("refuses at the daily cost limit with 503 capacity", async () => {
    await pool.query("INSERT INTO daily_cost (day, usd) VALUES (current_date, 1000) ON CONFLICT (day) DO UPDATE SET usd = 1000");
    const res = await post({ transcript: lines });
    expect(res.status).toBe(503);
    expect((await res.json()).code).toBe("capacity");
    await pool.query("UPDATE daily_cost SET usd = 0");
  });
});

describe("POST /v1/outcomes plan check", () => {
  const appWith = (over: Partial<Config>) => bareApp((a, ctx) => registerOutcomeRoutes(a, ctx, { or: new OpenRouter(cfg, fakeFetch) }), pool, { ...cfg, ...over });
  const send = (a: ReturnType<typeof bareApp>, acct: string) =>
    a.request("/v1/outcomes", { method: "POST", headers: { "content-type": "application/json", "x-test-account": acct }, body: JSON.stringify({ transcript: lines }) });
  const usage = async (acct: string) => (await pool.query("SELECT words, on_trial FROM usage_words WHERE account_id=$1", [acct])).rows;

  it("refuses an account with no plan and no trial words (402 no_plan) before the model is called", async () => {
    sent.length = 0;
    const a = await newAccount(pool);
    const res = await send(appWith({ TRIAL_WORDS: 0 }), a);
    expect(res.status).toBe(402);
    expect((await res.json()).code).toBe("no_plan");
    expect(sent).toHaveLength(0);
    expect(await usage(a)).toEqual([]);
    // the daily rewrite count was not spent either
    expect((await pool.query("SELECT count FROM outcome_rewrites WHERE account_id=$1", [a])).rows).toEqual([]);
  });

  it("counts the words against the trial and refuses once they no longer fit", async () => {
    const trial = appWith({ TRIAL_WORDS: 10 });
    const a = await newAccount(pool);
    expect((await send(trial, a)).status).toBe(200);
    expect(await usage(a)).toEqual([{ words: 6, on_trial: true }]);
    const res = await send(trial, a);
    expect(res.status).toBe(402);
    expect((await res.json()).code).toBe("quota_exceeded");
    expect(await usage(a)).toHaveLength(1);
  });

  it("lets an account with a live plan through and counts on the plan, not the trial", async () => {
    const a = await newAccount(pool);
    await pool.query(
      `INSERT INTO subscriptions (account_id, original_transaction_id, product_id, tier_id, status, original_purchase_date, period_start, period_end, environment)
       VALUES ($1, $2, 'x', 'personal', 'active', now(), now(), now() + interval '30 days', 'sandbox')`,
      [a, `outcomes-plan-${a}`],
    );
    expect((await send(appWith({ TRIAL_WORDS: 0 }), a)).status).toBe(200);
    expect(await usage(a)).toEqual([{ words: 6, on_trial: false }]);
  });

  it("gives the words back when the write fails", async () => {
    const a = await newAccount(pool);
    chatFails = true;
    expect((await send(appWith({ TRIAL_WORDS: 10 }), a)).status).toBe(502);
    chatFails = false;
    expect(await usage(a)).toEqual([]);
  });

  it("does not count words for a static key", async () => {
    const before = Number((await pool.query("SELECT count(*) AS n FROM usage_words")).rows[0].n);
    expect((await post({ transcript: lines }, null)).status).toBe(200);
    expect(Number((await pool.query("SELECT count(*) AS n FROM usage_words")).rows[0].n)).toBe(before);
  });
});
