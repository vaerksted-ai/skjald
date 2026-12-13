import { randomUUID } from "node:crypto";
import { z } from "zod";
import type { App, Ctx } from "../context.js";
import { OpenRouter } from "../openrouter.js";
import { writeOutcome } from "../outcome.js";
import { addDailyCost, dailyCostUsd, secondsToUtcMidnight } from "../quota.js";
import { costUsdTotal } from "../metrics.js";
import { decide, standing } from "../tiers.js";
import { log } from "../log.js";

const Line = z.object({ start: z.number().finite().min(0), speaker: z.string().max(200).nullable().optional(), text: z.string().max(100_000) });
const Body = z.object({
  transcript: z.array(Line).min(1).max(100_000),
  language: z.string().max(40).optional(),
  summaryLanguage: z.string().max(40).optional(),
});

/** Whitespace words; text with no spaces (zh, ja, th, ko) counts characters / 2, as the job word count does. */
export function wordCount(text: string): number {
  const words = text.trim().split(/\s+/).filter(Boolean).length;
  return words >= text.trim().length / 12 ? words : Math.ceil(text.trim().length / 2);
}

export interface OutcomeDeps {
  /** Tests inject one with a fake fetch. */
  or?: OpenRouter;
}

/** POST /v1/outcomes. Registered after the auth middleware. */
export function registerOutcomeRoutes(app: App, ctx: Ctx, deps: OutcomeDeps = {}): void {
  const { pool, cfg, now } = ctx;
  const or = deps.or ?? new OpenRouter(cfg);

  app.post("/v1/outcomes", async (c) => {
    const body = Body.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {transcript: [{start, speaker, text}], language?, summaryLanguage?}" }, 400);
    const lines = body.data.transcript.filter((l) => l.text.trim());
    if (!lines.length) return c.json({ error: "The transcript is empty" }, 400);
    const words = lines.reduce((n, l) => n + wordCount(l.text), 0);
    if (words > cfg.MAX_OUTCOME_WORDS) return c.json({ error: `The transcript is longer than ${cfg.MAX_OUTCOME_WORDS} words`, code: "too_long" }, 413);

    // A static key has no account: allowed, not limited, not counted.
    const accountId = c.get("accountId");

    // A rewrite spends the same model money as a job, so it needs the same standing: a live plan, or trial words left,
    // and it counts against that allowance (same rule and same words as a job, tiers.ts). Checked before the capacity
    // check so an account with no plan hears "no plan", not "at capacity".
    let usage: { jobId: string; onTrial: boolean } | null = null;
    if (accountId) {
      const st = await standing(pool, cfg, accountId, now());
      const d = decide(st, words);
      if (!d.ok) return c.json({ error: d.error, code: d.code, tier: d.tier, resetsAt: d.resetsAt }, d.status);
      usage = { jobId: randomUUID(), onTrial: st.mode === "trial" };
    }

    if (cfg.DAILY_COST_LIMIT_USD > 0 && (await dailyCostUsd(pool, now())) >= cfg.DAILY_COST_LIMIT_USD) {
      c.header("Retry-After", String(secondsToUtcMidnight(now())));
      return c.json({ error: "Skjald Cloud is at capacity right now. Try again later.", code: "capacity" }, 503);
    }

    // Per account per UTC day, one atomic upsert: the WHERE keeps the count at the limit, and no row back means refused.
    const day = now().toISOString().slice(0, 10);
    if (accountId) {
      const { rows } = await pool.query(
        `INSERT INTO outcome_rewrites (account_id, day, count) VALUES ($1,$2,1)
         ON CONFLICT (account_id, day) DO UPDATE SET count = outcome_rewrites.count + 1 WHERE outcome_rewrites.count < $3
         RETURNING count`,
        [accountId, day, cfg.OUTCOME_REWRITES_PER_DAY],
      );
      if (!rows[0]) {
        c.header("Retry-After", String(secondsToUtcMidnight(now())));
        return c.json({ error: "You have used today's outcome rewrites. Try again tomorrow.", code: "rate_limited" }, 429);
      }
    }

    try {
      // Count the words before the model runs, so parallel requests see each other's words; a failed write gives them back.
      if (usage && accountId) await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial, counted_at) VALUES ($1,$2,$3,$4,$5)", [usage.jobId, accountId, words, usage.onTrial, now()]);
      const { outcome, costUsd } = await writeOutcome(
        or,
        lines.map((l) => ({ start: l.start, end: l.start, speaker: l.speaker ?? null, text: l.text })),
        body.data.summaryLanguage,
      );
      await addDailyCost(pool, costUsd, now());
      if (costUsd > 0) costUsdTotal.inc({ model: "outcome", language: "unknown" }, costUsd);
      log("info", "outcome_written", { words, costUsd, account: accountId ? true : false });
      return c.json({ outcome });
    } catch (e) {
      // The writer failed: give the person their rewrite back. The message never carries transcript text.
      if (usage) await pool.query("DELETE FROM usage_words WHERE job_id = $1", [usage.jobId]).catch(() => {});
      if (accountId) await pool.query("UPDATE outcome_rewrites SET count = greatest(count - 1, 0) WHERE account_id = $1 AND day = $2", [accountId, day]).catch(() => {});
      log("error", "outcome_failed", { words, errorName: (e as Error).name });
      return c.json({ error: "The outcome could not be written. Try again." }, 502);
    }
  });
}
