import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";

vi.setConfig({ testTimeout: 60_000 });
import EmbeddedPostgres from "embedded-postgres";
import { serve } from "@hono/node-server";
import { execFileSync } from "node:child_process";
import { mkdtemp, readFile, stat } from "node:fs/promises";
import { randomUUID } from "node:crypto";
import os from "node:os";
import path from "node:path";
import { createApp } from "../src/app.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { InvalidTransaction, type AppleVerifier, type VerifiedNotification, type VerifiedTransaction } from "../src/entitlements.js";
import { OpenRouter } from "../src/openrouter.js";
import { deleteAccount } from "../src/accounts.js";
import { appleSubHash, decide, standing } from "../src/tiers.js";
import { countWords, estimateWords } from "../src/usage.js";
import { startWorker } from "../src/worker.js";

const PORT = 54402;
const STATIC = "static-key";
const DAY = 86400_000;
let pg: EmbeddedPostgres, pool: Pool, server: ReturnType<typeof serve>, base: string, cfg: Config, wav: string, stopWorker: () => void, dir: string;

// One chunk (CHUNK_SECONDS 300 > the 70 s file), so every job's transcript is exactly these ten words.
const TEN = "one two three four five six seven eight nine ten";
const fakeFetch = (async (url: string | URL | Request) => {
  if (String(url).endsWith("/audio/transcriptions")) return Response.json({ segments: [{ start: 0, end: 5, text: TEN }], usage: { cost: 0.01 } });
  return Response.json({ choices: [{ message: { content: JSON.stringify({ summary: "S", decisions: [], actions: [] }) } }], usage: { cost: 0.02 } });
}) as typeof fetch;

// ---- a fake Apple: payloads are JSON strings. Real verification is NOT exercised here (it needs Apple-signed data). ----
interface TxSpec { orig: string; txid?: string; product?: string; days?: number; token?: string | null; env?: "Sandbox" | "Production"; revoked?: boolean; bundle?: string }
const txStr = (o: TxSpec) => JSON.stringify({ kind: "tx", ...o });
const parseTx = (o: TxSpec): VerifiedTransaction => ({
  originalTransactionId: o.orig,
  transactionId: o.txid,
  productId: o.product ?? "p.personal",
  bundleId: o.bundle ?? "skjald.vaerksted.ai",
  environment: o.env ?? "Sandbox",
  expiresAt: new Date(Date.now() + (o.days ?? 20) * DAY),
  originalPurchaseDate: new Date(Date.now() - 10 * DAY),
  purchaseDate: new Date(Date.now() - 10 * DAY),
  revoked: !!o.revoked,
  appAccountToken: o.token ?? null,
});
interface NoteSpec { uuid?: string; type: string; subtype?: string; tx?: TxSpec | null; renewal?: { willRenew?: boolean; next?: string; graceDays?: number }; date?: number }
let clock = Date.now();
const noteStr = (o: NoteSpec) => JSON.stringify({ kind: "note", uuid: o.uuid ?? randomUUID(), date: o.date ?? ++clock, ...o });
const fakeApple: AppleVerifier = {
  async verify(s) {
    let o: { kind?: string } & TxSpec;
    try { o = JSON.parse(s); } catch { throw new InvalidTransaction("bad"); }
    if (o.kind !== "tx") throw new InvalidTransaction("bad");
    return parseTx(o);
  },
  async verifyNotification(s): Promise<VerifiedNotification> {
    let o: NoteSpec & { kind?: string };
    try { o = JSON.parse(s); } catch { throw new InvalidTransaction("bad"); }
    if (o.kind !== "note") throw new InvalidTransaction("bad");
    return {
      notificationUUID: o.uuid!,
      type: o.type,
      subtype: o.subtype ?? null,
      signedDate: new Date(o.date!),
      environment: o.tx?.env ?? "Sandbox",
      transaction: o.tx ? parseTx(o.tx) : null,
      renewal: o.renewal
        ? { willRenew: o.renewal.willRenew ?? null, autoRenewProductId: o.renewal.next ?? null, gracePeriodExpiresDate: o.renewal.graceDays ? new Date(Date.now() + o.renewal.graceDays * DAY) : null, isInBillingRetryPeriod: null }
        : null,
    };
  },
};

beforeAll(async () => {
  dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-billing-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: PORT, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  wav = path.join(dir, "tone.wav");
  execFileSync("ffmpeg", ["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=70", wav]);
  const bytes = (await stat(wav)).size;
  cfg = loadConfig({
    DATABASE_URL: `postgres://t:t@localhost:${PORT}/t`,
    OPENROUTER_API_KEY: "x",
    API_KEYS: `skjald:${STATIC}`,
    DATA_DIR: path.join(dir, "data"),
    CHUNK_SECONDS: "300",
    DEV_LOGIN: "1",
    TRUST_PROXY: "true",
    INSTALL_JOBS_PER_HOUR: "1000",
    APPLE_PRODUCT_TIERS: JSON.stringify({ "p.entry": "entry", "p.personal": "personal", "p.business": "business", "p.pro": "pro", "p.cloud39": "cloud39", "p.cloud79": "cloud79" }),
    ESTIMATE_BITRATE_BPS: String(Math.round((bytes * 8) / 70)), // the upload-size estimate then comes to 70 s, like the real duration
    WORDS_PER_AUDIO_MINUTE: "60", // an estimate of 70 words for the 70 s file
  });
  pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
  server = serve({ fetch: createApp(pool, cfg, { apple: fakeApple }).fetch, port: 0 });
  base = `http://localhost:${(server.address() as { port: number }).port}`;
  stopWorker = startWorker(pool, new OpenRouter(cfg, fakeFetch), cfg);
}, 120_000);

afterAll(async () => {
  stopWorker?.();
  server?.close();
  await pool?.end();
  await pg?.stop();
});

async function withCfg<T>(o: Partial<Config>, fn: () => Promise<T>): Promise<T> {
  const old = Object.fromEntries(Object.keys(o).map((k) => [k, (cfg as Record<string, unknown>)[k]]));
  Object.assign(cfg, o);
  try {
    return await fn();
  } finally {
    Object.assign(cfg, old);
  }
}

let n = 0;
interface Acct { id: string; token: string; appAccountToken: string; h: Record<string, string> }
async function newAccount(): Promise<Acct> {
  const res = await fetch(`${base}/v1/auth/dev`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ email: `u${++n}-${randomUUID().slice(0, 6)}@example.com` }) });
  expect(res.status).toBe(200);
  const j = (await res.json()) as { token: string; account: { id: string; appAccountToken: string } };
  return { id: j.account.id, token: j.token, appAccountToken: j.account.appAccountToken, h: { Authorization: `Bearer ${j.token}` } };
}
async function subscribed(product: string): Promise<Acct> {
  const a = await newAccount();
  await subscribe(a, product);
  return a;
}
/** An account signed in with Apple (it has an Apple identity), the only kind that gets the trial. */
async function appleAccount(): Promise<Acct> {
  const a = await newAccount();
  await pool.query("UPDATE accounts SET apple_sub = $2 WHERE id = $1", [a.id, `apple-${randomUUID()}`]);
  return a;
}
const staticH = { Authorization: `Bearer ${STATIC}` };
const json = { "content-type": "application/json" };
async function upload(h: Record<string, string>) {
  const form = new FormData();
  form.set("metadata", JSON.stringify({ source: "mac", diarize: false }));
  form.set("audio", new Blob([await readFile(wav)]), "tone.wav");
  return fetch(`${base}/v1/jobs`, { method: "POST", headers: h, body: form });
}
async function finish(h: Record<string, string>, jobId: string) {
  let j: { status: string } = { status: "" };
  for (let i = 0; i < 150 && !["done", "failed", "cancelled"].includes(j.status); i++) {
    await new Promise((r) => setTimeout(r, 200));
    j = (await (await fetch(`${base}/v1/jobs/${jobId}`, { headers: h })).json()) as { status: string };
  }
  return j.status;
}
/** Submits a job and waits for it to be done, and for its usage row to be written (the worker sets done first, then records usage). */
async function runJob(a: Acct) {
  const res = await upload(a.h);
  expect(res.status).toBe(202);
  const { jobId } = (await res.json()) as { jobId: string };
  const st = await finish(a.h, jobId);
  if (st !== "done") throw new Error(`job ${st}: ${JSON.stringify((await pool.query("SELECT status, error FROM jobs WHERE id = $1", [jobId])).rows[0])}`);
  for (let i = 0; i < 100; i++) {
    if ((await pool.query("SELECT 1 FROM usage_words WHERE job_id = $1", [jobId])).rowCount) return jobId;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`job ${jobId} is done but its usage row never appeared`);
}
interface Me { account: { id: string; email: string | null; appAccountToken: string }; tier: { id: string; name: string; wordsPerPeriod: number } | null; subscription: { status: string; expiresAt: string; willRenew: boolean; source: string } | null; usage: { words: number; limitWords: number; periodStart: string | null; periodEnd: string | null }; trial: { wordsLeft: number } | null }
const me = async (a: Acct) => (await (await fetch(`${base}/v1/me`, { headers: a.h })).json()) as Me;
const put = (a: Acct, signedTransaction: string) => fetch(`${base}/v1/entitlements/apple`, { method: "PUT", headers: { ...a.h, ...json }, body: JSON.stringify({ signedTransaction }) });
const notify = (spec: NoteSpec) => fetch(`${base}/v1/apple/notifications`, { method: "POST", headers: json, body: JSON.stringify({ signedPayload: noteStr(spec) }) });
const setTier = (id: string, words: number) => pool.query("UPDATE tiers SET words_per_period = $2 WHERE id = $1", [id, words]);
/** Subscribes an account (through the app's PUT) to a tier's product. */
async function subscribe(a: Acct, product = "p.personal", orig = `orig-${randomUUID()}`) {
  const r = await put(a, txStr({ orig, product, token: a.appAccountToken }));
  expect(r.status).toBe(200);
  return orig;
}

describe("words", () => {
  it("counts whitespace words, and characters / 2 for zh, ja, th, ko", () => {
    const lines = (...t: string[]) => t.map((text, i) => ({ start: i, end: i + 1, speaker: null, text }));
    expect(countWords(lines("Hello there,  world", "  one\ttwo\nthree "), "en")).toBe(6);
    expect(countWords(lines(""), null)).toBe(0);
    expect(countWords(lines("今天我们讨论项目计划"), "zh")).toBe(5); // 10 characters
    expect(countWords(lines("今天 我们", "讨论 项目计划"), "zh")).toBe(5); // spaces do not count: 10 characters
    expect(countWords(lines("東京は晴れです"), "ja")).toBe(4); // 7 characters, rounded up
    expect(countWords(lines("สวัสดีครับ"), "th")).toBe(5);
    expect(countWords(lines("안녕하세요"), "ko")).toBe(3);
    expect(countWords(lines("今天我们讨论"), "zh-CN")).toBe(3);
    expect(countWords(lines("hello world"), "da")).toBe(2);
  });
  it("estimates words from audio seconds", () => {
    expect(estimateWords(60)).toBe(150);
    expect(estimateWords(70, 60)).toBe(70);
    expect(estimateWords(0.1)).toBe(1);
  });
  it("decides: fits, trial used up, quota exceeded with tier and resetsAt", () => {
    const base = { mode: "plan" as const, tier: { id: "personal", name: "Personal Cloud", wordsPerPeriod: 100, rank: 1 }, limitWords: 100, usedWords: 0, reservedWords: 0, periodEnd: new Date("2030-01-01T00:00:00Z") };
    expect(decide(base, 100).ok).toBe(true);
    expect(decide({ ...base, usedWords: 40, reservedWords: 30 }, 31)).toMatchObject({ ok: false, code: "quota_exceeded", tier: "personal", resetsAt: "2030-01-01T00:00:00.000Z" });
    expect(decide({ ...base, usedWords: 130 }, 1)).toMatchObject({ ok: false, code: "quota_exceeded" }); // an overshoot leaves nothing
    const trial = { ...base, mode: "trial" as const, tier: null };
    expect(decide({ ...trial, usedWords: 100 }, 1)).toMatchObject({ ok: false, code: "no_plan" });
    expect(decide({ ...trial, usedWords: 60 }, 50)).toMatchObject({ ok: false, code: "quota_exceeded" });
    // TRIAL_WORDS=0: no free allowance, so Cloud is for paid plans only, and the refusal says that.
    expect(decide({ ...trial, limitWords: 0, usedWords: 0 }, 1)).toMatchObject({ ok: false, code: "no_plan", error: expect.stringContaining("paid plan") });
  });
});

describe("migrations", () => {
  it("seeds the placeholder tiers", async () => {
    const { rows } = await pool.query("SELECT id, words_per_period, rank FROM tiers ORDER BY rank");
    expect(rows).toEqual([
      { id: "trial", words_per_period: 27000, rank: 0 },
      { id: "entry", words_per_period: 18000, rank: 1 },
      { id: "cloud29", words_per_period: 36000, rank: 2 },
      { id: "cloud39", words_per_period: 54000, rank: 3 },
      { id: "personal", words_per_period: 70000, rank: 4 },
      { id: "cloud59", words_per_period: 81000, rank: 5 },
      { id: "cloud79", words_per_period: 126000, rank: 6 },
      { id: "business", words_per_period: 170000, rank: 7 },
      { id: "cloudunlimited", words_per_period: 540000, rank: 8 },
      { id: "pro", words_per_period: 1000000, rank: 9 },
      { id: "enterprise", words_per_period: 5000000, rank: 10 },
    ]);
  });
});

describe("GET /v1/me", () => {
  it("shows a new Sign in with Apple account on the 3 hour trial (27,000 words)", async () => {
    const a = await appleAccount();
    const m = await me(a);
    expect(m.account).toMatchObject({ id: a.id, appAccountToken: a.appAccountToken });
    expect(m.tier).toBeNull();
    expect(m.subscription).toBeNull();
    expect(m.trial).toEqual({ wordsLeft: 27000 });
    expect(m.usage).toEqual({ words: 0, limitWords: 27000, topupWords: 0, periodStart: null, periodEnd: null });
  });
  it("gives an email-code account no trial", async () => {
    const a = await newAccount();
    const m = await me(a);
    expect(m.trial).toEqual({ wordsLeft: 0 });
    expect(m.usage.limitWords).toBe(0);
    const res = await upload(a.h);
    expect(res.status).toBe(402);
    expect(await res.json()).toMatchObject({ code: "no_plan", error: expect.stringContaining("paid plan") });
  });
  it("is 403 for a static key and 401 without a token", async () => {
    expect((await fetch(`${base}/v1/me`, { headers: staticH })).status).toBe(403);
    expect((await fetch(`${base}/v1/me`)).status).toBe(401);
  });
  it("TRIAL_WORDS overrides the trial's size", async () => {
    const a = await newAccount();
    await withCfg({ TRIAL_WORDS: 1_000_000 }, async () => expect((await me(a)).trial).toEqual({ wordsLeft: 1_000_000 }));
  });
});

describe("trial", () => {
  it("is once per account: used words stay used, signing in again does not reset them", async () => {
    const a = await appleAccount();
    await runJob(a);
    expect(await me(a)).toMatchObject({ usage: { words: 10, limitWords: 27000 }, trial: { wordsLeft: 26990 } });
    const again = await fetch(`${base}/v1/auth/dev`, { method: "POST", headers: json, body: JSON.stringify({ email: (await me(a)).account.email }) });
    const b = { ...a, h: { Authorization: `Bearer ${((await again.json()) as { token: string }).token}` } };
    expect((await me(b)).trial).toEqual({ wordsLeft: 26990 });
    // Another Apple account has its own trial.
    expect((await me(await appleAccount())).trial).toEqual({ wordsLeft: 27000 });
  });
  it("is once per Apple account even after the account is deleted and made again", async () => {
    const sub = `apple-${randomUUID()}`;
    const first = await newAccount();
    await pool.query("UPDATE accounts SET apple_sub = $2 WHERE id = $1", [first.id, sub]);
    await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial) VALUES (gen_random_uuid(), $1, 20000, true)", [first.id]);
    await deleteAccount(pool, cfg, first.id);
    const second = await newAccount();
    await pool.query("UPDATE accounts SET apple_sub = $2 WHERE id = $1", [second.id, sub]);
    expect((await me(second)).trial).toEqual({ wordsLeft: 7000 });
    // Nothing is kept for an Apple account that used none of its trial.
    const quiet = `apple-${randomUUID()}`;
    const q = await newAccount();
    await pool.query("UPDATE accounts SET apple_sub = $2 WHERE id = $1", [q.id, quiet]);
    await deleteAccount(pool, cfg, q.id);
    expect((await pool.query("SELECT 1 FROM trial_spent WHERE apple_sub_hash = $1", [appleSubHash(quiet)])).rowCount).toBe(0);
  });
  it("refuses a job that does not fit the words left (quota_exceeded), and an exhausted trial (no_plan)", async () => {
    const a = await appleAccount();
    await withCfg({ TRIAL_WORDS: 75 }, async () => {
      await runJob(a); // estimate 70 <= 75, real 10 -> 65 left
      const res = await upload(a.h); // estimate 70 > 65
      expect(res.status).toBe(402);
      expect(await res.json()).toMatchObject({ code: "quota_exceeded" });
      await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial) VALUES (gen_random_uuid(), $1, 65, true)", [a.id]);
      const res2 = await upload(a.h);
      expect(res2.status).toBe(402);
      expect(await res2.json()).toMatchObject({ code: "no_plan" });
    });
  });
  it("lets the last job overshoot by its own size, then refuses the next", async () => {
    const a = await newAccount();
    await withCfg({ TRIAL_WORDS: 5, WORDS_PER_AUDIO_MINUTE: 3 }, async () => {
      await runJob(a); // estimate 4 <= 5, real 10: 10 of 5 used
      expect((await me(a)).usage.words).toBe(10);
      expect((await me(a)).trial).toEqual({ wordsLeft: 0 });
      const res = await upload(a.h);
      expect(res.status).toBe(402);
      expect(await res.json()).toMatchObject({ code: "no_plan" });
    });
  });
  it("a static key bypasses the plan and counts nothing", async () => {
    await withCfg({ TRIAL_WORDS: 0 }, async () => {
      const res = await upload(staticH);
      expect(res.status).toBe(202);
      const { jobId } = (await res.json()) as { jobId: string };
      expect(await finish(staticH, jobId)).toBe("done");
      expect((await pool.query("SELECT count(*)::int AS n FROM usage_words WHERE job_id = $1", [jobId])).rows[0].n).toBe(0);
    });
  });
});

describe("the 26 Dec 2026 ladder", () => {
  it("gives Cloud 39 six hours (54,000 words) and Cloud 79 fourteen hours (126,000 words), and the higher plan wins", async () => {
    const a = await subscribed("p.cloud39");
    expect((await me(a)).tier).toEqual({ id: "cloud39", name: "Cloud 39", wordsPerPeriod: 54000 });
    expect((await standing(pool, cfg, a.id)).limitWords).toBe(54000);
    const b = await subscribed("p.cloud79");
    expect((await me(b)).tier).toEqual({ id: "cloud79", name: "Cloud 79", wordsPerPeriod: 126000 });
    expect((await standing(pool, cfg, b.id)).limitWords).toBe(126000);
    await subscribe(a, "p.cloud79");
    expect((await me(a)).tier?.id).toBe("cloud79");
  });
});

describe("a tier's limit", () => {
  it("counts reservations of jobs in flight, refuses with tier and resetsAt, and allows the last job by overshoot", async () => {
    const a = await newAccount();
    await subscribe(a, "p.personal");
    await setTier("personal", 100);
    try {
      const m = await me(a);
      expect(m.tier).toEqual({ id: "personal", name: "Personal Cloud", wordsPerPeriod: 100 });
      expect(m.subscription).toMatchObject({ status: "active", willRenew: true, source: "apple" });
      expect(m.trial).toBeNull();
      expect(m.usage.limitWords).toBe(100);
      expect(m.usage.periodStart).not.toBeNull();

      // A job in flight holds 70 words: a second 70-word recording does not fit in the 30 left.
      const flight = randomUUID();
      await pool.query("INSERT INTO jobs (id, app_id, account_id, status, request, reserved_words) VALUES ($1,$2,$3,'transcribing','{}',70)", [flight, `account:${a.id}`, a.id]);
      const res = await upload(a.h);
      expect(res.status).toBe(402);
      const body = (await res.json()) as { code: string; tier: string; resetsAt: string };
      expect(body).toMatchObject({ code: "quota_exceeded", tier: "personal" });
      expect(body.resetsAt).toBe(m.usage.periodEnd);
      // Cancelled/failed: its reservation goes back.
      await pool.query("UPDATE jobs SET status = 'failed' WHERE id = $1", [flight]);
      await runJob(a); // est 70 <= 100, real 10
      expect((await me(a)).usage.words).toBe(10);

      // Overshoot: estimates of 2 words, real counts of 10.
      await withCfg({ WORDS_PER_AUDIO_MINUTE: 1 }, async () => {
        await setTier("personal", 12);
        await runJob(a); // 10 used, 2 left, est 2 fits: ends at 20
        expect((await me(a)).usage.words).toBe(20);
        expect((await upload(a.h)).status).toBe(402);
      });
    } finally {
      await setTier("personal", 70000);
    }
  });
  it("resets at the subscription's own period, not the calendar's", async () => {
    const a = await newAccount();
    await subscribe(a, "p.personal");
    const sub = (await pool.query("SELECT original_purchase_date FROM subscriptions WHERE account_id = $1", [a.id])).rows[0];
    const anchor: Date = sub.original_purchase_date;
    await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial, counted_at) VALUES (gen_random_uuid(), $1, 777, false, now())", [a.id]);
    const st = await standing(pool, cfg, a.id, new Date());
    expect(st.usedWords).toBe(777);
    expect(st.periodStart!.getTime()).toBe(anchor.getTime()); // the first period starts at the original purchase, 10 days ago
    // A moment inside the next period (access is still granted for the test by moving the period end out).
    await pool.query("UPDATE subscriptions SET period_end = now() + interval '90 days' WHERE account_id = $1", [a.id]);
    const later = new Date(st.periodEnd!.getTime() + DAY);
    const next = await standing(pool, cfg, a.id, later);
    expect(next.usedWords).toBe(0);
    expect(next.periodStart!.getTime()).toBe(st.periodEnd!.getTime());
  });
  it("the plan's words do not touch the trial's and vice versa", async () => {
    const a = await appleAccount();
    await runJob(a); // trial: 10
    await subscribe(a, "p.personal");
    await runJob(a); // plan: 10
    const t = await pool.query("SELECT on_trial, sum(words)::int AS w FROM usage_words WHERE account_id = $1 GROUP BY on_trial ORDER BY on_trial", [a.id]);
    expect(t.rows).toEqual([{ on_trial: false, w: 10 }, { on_trial: true, w: 10 }]);
    expect((await me(a)).usage.words).toBe(10);
  });
  it("the worker re-checks with the real duration: an upload whose size under-estimated is failed, costs nothing", async () => {
    const a = await newAccount();
    await subscribe(a, "p.personal");
    await setTier("personal", 50);
    try {
      await withCfg({ ESTIMATE_BITRATE_BPS: 1e12 }, async () => {
        const res = await upload(a.h); // estimate from the size: 1 word, admitted
        expect(res.status).toBe(202);
        const { jobId } = (await res.json()) as { jobId: string };
        expect(await finish(a.h, jobId)).toBe("failed"); // real duration 70 s = 70 words > 50
        const j = (await pool.query("SELECT error, reserved_words FROM jobs WHERE id = $1", [jobId])).rows[0];
        expect(j).toEqual({ error: "quota_exceeded", reserved_words: 0 });
        expect((await me(a)).usage.words).toBe(0);
      });
    } finally {
      await setTier("personal", 70000);
    }
  });
  it("a failed job costs nothing and releases its reservation", async () => {
    const a = await newAccount();
    const res = await upload(a.h);
    const { jobId } = (await res.json()) as { jobId: string };
    await finish(a.h, jobId);
    const failing = randomUUID();
    await pool.query("INSERT INTO jobs (id, app_id, account_id, status, request, reserved_words, error) VALUES ($1,$2,$3,'failed','{}',70,'x')", [failing, `account:${a.id}`, a.id]);
    const st = await standing(pool, cfg, a.id);
    expect(st.reservedWords).toBe(0); // only jobs in flight reserve
    const { releaseReservation } = await import("../src/usage.js");
    await releaseReservation(pool, failing);
    expect((await pool.query("SELECT reserved_words FROM jobs WHERE id = $1", [failing])).rows[0].reserved_words).toBe(0);
  });
});

describe("the entry tier", () => {
  it("an Apple transaction for the entry product gets the tier and its 18,000 word limit", async () => {
    const a = await newAccount();
    const r = await put(a, txStr({ orig: `entry-${randomUUID()}`, product: "p.entry", token: a.appAccountToken }));
    expect(r.status).toBe(200);
    expect(await r.json()).toMatchObject({ tier: { id: "entry", name: "Skjald Entry", wordsPerPeriod: 18000 }, status: "active" });
    const m = await me(a);
    expect(m.tier).toEqual({ id: "entry", name: "Skjald Entry", wordsPerPeriod: 18000 });
    expect(m.trial).toBeNull();
    expect(m.usage.limitWords).toBe(18000);
  });
  it("refuses a recording over the words left, with the usual quota message and the entry tier", async () => {
    const a = await newAccount();
    await subscribe(a, "p.entry");
    await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial) VALUES (gen_random_uuid(), $1, 17950, false)", [a.id]); // 50 left, the recording estimates 70
    const res = await upload(a.h);
    expect(res.status).toBe(402);
    const body = (await res.json()) as { code: string; error: string; tier: string; resetsAt: string };
    expect(body).toMatchObject({ code: "quota_exceeded", error: "This recording is longer than the words you have left this period", tier: "entry" });
    expect(body.resetsAt).toBe((await me(a)).usage.periodEnd);
  });
  it("ranks between the trial and Personal Cloud, so a higher live plan wins", async () => {
    const ranks = await pool.query("SELECT id FROM tiers ORDER BY rank");
    expect(ranks.rows.map((r) => r.id)).toEqual(["trial", "entry", "cloud29", "cloud39", "personal", "cloud59", "cloud79", "business", "cloudunlimited", "pro", "enterprise"]);
    // The server no longer BINDS a second live plan (billing-p1.test.ts), but rows from before that rule can exist: the higher rank still wins.
    const second = (acc: Acct, product: string, tier: string) =>
      pool.query(
        `INSERT INTO subscriptions (account_id, original_transaction_id, product_id, tier_id, status, original_purchase_date, period_start, period_end, will_renew, environment)
         VALUES ($1,$2,$3,$4,'active', now() - interval '10 days', now() - interval '10 days', now() + interval '20 days', true, 'sandbox')`,
        [acc.id, `legacy-${randomUUID()}`, product, tier],
      );
    const a = await newAccount();
    await subscribe(a, "p.entry");
    await second(a, "p.personal", "personal");
    expect((await me(a)).tier?.id).toBe("personal");
    const b = await newAccount();
    await subscribe(b, "p.business");
    await second(b, "p.entry", "entry");
    expect((await me(b)).tier?.id).toBe("business");
  });
  it("gives Personal Cloud 70,000 words and Business 170,000", async () => {
    const a = await newAccount();
    await subscribe(a, "p.personal");
    expect((await me(a)).tier).toEqual({ id: "personal", name: "Personal Cloud", wordsPerPeriod: 70000 });
    const b = await newAccount();
    await subscribe(b, "p.business");
    expect((await me(b)).tier).toEqual({ id: "business", name: "Business", wordsPerPeriod: 170000 });
  });
});

describe("the paid tiers' ceilings", () => {
  it("meters Personal Cloud at 70,000 words and Business at 170,000, and leaves the entry tier and the trial (27,000 words) alone", async () => {
    const a = await newAccount();
    await subscribe(a, "p.personal");
    expect((await me(a)).usage.limitWords).toBe(70000);
    await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial) VALUES (gen_random_uuid(), $1, 69950, false)", [a.id]); // 50 left, the recording estimates 70
    const refusedA = await upload(a.h);
    expect(refusedA.status).toBe(402);
    expect(await refusedA.json()).toMatchObject({ code: "quota_exceeded", tier: "personal" });

    const b = await newAccount();
    await subscribe(b, "p.business");
    expect((await me(b)).usage.limitWords).toBe(170000);
    await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial) VALUES (gen_random_uuid(), $1, 69950, false)", [b.id]); // over Personal Cloud's ceiling, far under Business's
    expect((await me(b)).usage.words).toBe(69950);
    await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial) VALUES (gen_random_uuid(), $1, 100000, false)", [b.id]); // 169,950 used: 50 left
    const refusedB = await upload(b.h);
    expect(refusedB.status).toBe(402);
    expect(await refusedB.json()).toMatchObject({ code: "quota_exceeded", tier: "business" });

    const { rows } = await pool.query("SELECT id, words_per_period FROM tiers WHERE id IN ('trial', 'entry') ORDER BY rank");
    expect(rows).toEqual([{ id: "trial", words_per_period: 27000 }, { id: "entry", words_per_period: 18000 }]);
  });
});

describe("usage ledger", () => {
  it("keeps a row per job with its words, and the usage survives deleting the job", async () => {
    const a = await appleAccount();
    const jobId = await runJob(a);
    const led = (await pool.query("SELECT * FROM usage_ledger WHERE id = $1", [jobId])).rows[0];
    expect(led).toMatchObject({ account_id: a.id, status: "done", words: 10 });
    expect(led.audio_seconds).toBeGreaterThan(60);
    expect(Number(led.cost_usd)).toBeGreaterThan(0);
    await pool.query("DELETE FROM jobs WHERE id = $1", [jobId]);
    expect((await me(a)).usage.words).toBe(10);
  });
});

describe("PUT /v1/entitlements/apple", () => {
  it("binds a transaction to the signed-in account, reading the environment from it", async () => {
    const a = await newAccount();
    const r = await put(a, txStr({ orig: "o-env-1", product: "p.business", env: "Production", token: a.appAccountToken }));
    expect(r.status).toBe(200);
    expect(await r.json()).toMatchObject({ tier: { id: "business", wordsPerPeriod: 170000 }, status: "active" });
    const s = (await pool.query("SELECT environment, account_id FROM subscriptions WHERE original_transaction_id = 'o-env-1'")).rows[0];
    expect(s).toEqual({ environment: "production", account_id: a.id });
    expect((await me(a)).tier?.id).toBe("business");
    const b = await newAccount();
    const sandbox = await put(b, txStr({ orig: "o-env-2", env: "Sandbox" }));
    expect(sandbox.status).toBe(200);
    expect((await pool.query("SELECT environment FROM subscriptions WHERE original_transaction_id = 'o-env-2'")).rows[0].environment).toBe("sandbox");
  });
  it("is idempotent for the same account (restore on another device)", async () => {
    const a = await newAccount();
    const o = await subscribe(a);
    expect((await put(a, txStr({ orig: o }))).status).toBe(200);
    expect((await pool.query("SELECT count(*)::int AS n FROM subscriptions WHERE original_transaction_id = $1", [o])).rows[0].n).toBe(1);
  });
  it("409 when another account owns the transaction, 409 for another account's appAccountToken", async () => {
    const a = await newAccount();
    const b = await newAccount();
    const o = await subscribe(a);
    expect((await put(b, txStr({ orig: o }))).status).toBe(409);
    expect((await put(b, txStr({ orig: "o-new-for-token", token: a.appAccountToken }))).status).toBe(409);
    expect((await pool.query("SELECT count(*)::int AS n FROM subscriptions WHERE original_transaction_id = 'o-new-for-token'")).rows[0].n).toBe(0);
  });
  it("422 for an invalid, other-app or other-product transaction; 403 for a static key; 400 for a bad body", async () => {
    const a = await newAccount();
    expect((await put(a, "garbage-garbage")).status).toBe(422);
    expect((await put(a, txStr({ orig: "x1", bundle: "com.other.app" }))).status).toBe(422);
    expect((await put(a, txStr({ orig: "x2", product: "other.product" }))).status).toBe(422);
    expect((await fetch(`${base}/v1/entitlements/apple`, { method: "PUT", headers: { ...staticH, ...json }, body: JSON.stringify({ signedTransaction: txStr({ orig: "x3" }) }) })).status).toBe(403);
    expect((await fetch(`${base}/v1/entitlements/apple`, { method: "PUT", headers: { ...a.h, ...json }, body: "{}" })).status).toBe(400);
  });
  it("an expired or revoked transaction binds but gives no plan", async () => {
    const a = await newAccount();
    expect((await put(a, txStr({ orig: "o-exp", days: -2 }))).status).toBe(200);
    expect(await me(a)).toMatchObject({ tier: null, subscription: { status: "expired" } });
    const b = await newAccount();
    expect(await (await put(b, txStr({ orig: "o-rev", revoked: true }))).json()).toMatchObject({ status: "revoked" });
    expect((await me(b)).tier).toBeNull();
  });
});

const putTopup = (a: Acct, signedTransaction: string) => fetch(`${base}/v1/topups/apple`, { method: "PUT", headers: { ...a.h, ...json }, body: JSON.stringify({ signedTransaction }) });
const topupTx = (a: Acct, txid: string, o: Partial<TxSpec> = {}) => txStr({ orig: txid, txid, product: "3008", token: a.appAccountToken, ...o });

describe("PUT /v1/topups/apple", () => {
  it("puts 10 hours on the balance of a plan account, once per purchase", async () => {
    const a = await newAccount();
    await subscribe(a);
    const before = (await me(a)).usage.limitWords;
    const r = await putTopup(a, topupTx(a, "tx-top-1"));
    expect(r.status).toBe(200);
    const words = 10 * 60 * cfg.WORDS_PER_AUDIO_MINUTE;
    expect(await r.json()).toEqual({ hours: 10, credited: true, topupWords: words });
    expect((await me(a)).usage.limitWords).toBe(before + words);
    // The app sends it again (a lost answer, or Apple handing out the unfinished purchase): nothing more is added.
    const again = await putTopup(a, topupTx(a, "tx-top-1"));
    expect(again.status).toBe(200);
    expect(await again.json()).toMatchObject({ hours: 10, credited: false, topupWords: words });
    expect((await pool.query("SELECT count(*)::int AS n FROM topups WHERE account_id = $1", [a.id])).rows[0].n).toBe(1);
    // A second purchase has its own transaction id and adds another 10 hours.
    expect(await (await putTopup(a, topupTx(a, "tx-top-2"))).json()).toMatchObject({ credited: true, topupWords: 2 * words });
  });
  it("does not create a subscription row, and an Apple notification for the consumable is ignored", async () => {
    const a = await newAccount();
    await putTopup(a, topupTx(a, "tx-top-3"));
    expect((await pool.query("SELECT count(*)::int AS n FROM subscriptions WHERE account_id = $1", [a.id])).rows[0].n).toBe(0);
    const n = await notify({ type: "REFUND", tx: { orig: "tx-top-3", txid: "tx-top-3", product: "3008", token: a.appAccountToken } });
    expect(n.status).toBe(200);
    expect((await pool.query("SELECT count(*)::int AS n FROM subscriptions WHERE original_transaction_id = 'tx-top-3'")).rows[0].n).toBe(0);
  });
  it("a refund notice takes the 10 hours off the balance, and the purchase cannot be credited again", async () => {
    const a = await newAccount();
    await subscribe(a);
    const words = 10 * 60 * cfg.WORDS_PER_AUDIO_MINUTE;
    const before = (await me(a)).usage.limitWords;
    await putTopup(a, topupTx(a, "tx-top-11"));
    await putTopup(a, topupTx(a, "tx-top-12"));
    expect((await me(a)).usage.limitWords).toBe(before + 2 * words);
    // A notice for a purchase we never recorded leaves the balance alone.
    await notify({ type: "REFUND", tx: { orig: "tx-top-99", txid: "tx-top-99", product: "3008", token: a.appAccountToken } });
    expect((await me(a)).usage.limitWords).toBe(before + 2 * words);
    expect((await notify({ type: "REFUND", tx: { orig: "tx-top-11", txid: "tx-top-11", product: "3008", token: a.appAccountToken, revoked: true } })).status).toBe(200);
    expect((await me(a)).usage.limitWords).toBe(before + words); // only the refunded purchase went
    // The same notice again, and the app sending the refunded purchase again, change nothing.
    await notify({ type: "REFUND", tx: { orig: "tx-top-11", txid: "tx-top-11", product: "3008", token: a.appAccountToken, revoked: true } });
    expect(await (await putTopup(a, topupTx(a, "tx-top-11"))).json()).toMatchObject({ credited: false });
    expect((await me(a)).usage.limitWords).toBe(before + words);
    expect((await pool.query("SELECT count(*)::int AS n FROM topups WHERE account_id = $1", [a.id])).rows[0].n).toBe(2);
  });
  it("hours already used from a refunded purchase are not taken from the next purchase", async () => {
    const a = await newAccount();
    await subscribe(a);
    const words = 10 * 60 * cfg.WORDS_PER_AUDIO_MINUTE;
    const before = (await me(a)).usage.limitWords;
    await putTopup(a, topupTx(a, "tx-top-21"));
    // Four of the ten hours are used before the refund.
    await pool.query("INSERT INTO usage_words (job_id, account_id, words, on_trial, from_topup) VALUES (gen_random_uuid(), $1, $2, false, $2)", [a.id, (words * 4) / 10]);
    expect((await me(a)).usage.limitWords).toBe(before + words * 0.6);
    await notify({ type: "REFUND", tx: { orig: "tx-top-21", txid: "tx-top-21", product: "3008", token: a.appAccountToken, revoked: true } });
    expect((await me(a)).usage.limitWords).toBe(before);
    // The next purchase is a full pack, and the same notice again changes nothing.
    await putTopup(a, topupTx(a, "tx-top-22"));
    await notify({ type: "REFUND", tx: { orig: "tx-top-21", txid: "tx-top-21", product: "3008", token: a.appAccountToken, revoked: true } });
    expect((await me(a)).usage.limitWords).toBe(before + words);
  });
  it("409 for another account's purchase, whether by token or by transaction id", async () => {
    const a = await newAccount();
    const b = await newAccount();
    expect((await putTopup(a, topupTx(a, "tx-top-4"))).status).toBe(200);
    expect((await putTopup(b, topupTx(a, "tx-top-5"))).status).toBe(409); // a's token on b's request
    expect((await putTopup(b, topupTx(b, "tx-top-4"))).status).toBe(409); // an id a already holds
    expect((await putTopup(b, txStr({ orig: "tx-top-6", txid: "tx-top-6", product: "3008" }))).status).toBe(409); // no token at all
    expect((await pool.query("SELECT count(*)::int AS n FROM topups WHERE account_id = $1", [b.id])).rows[0].n).toBe(0);
  });
  it("422 for a refunded purchase, another product, another app or an invalid transaction; 403 for a static key; 400 for a bad body", async () => {
    const a = await newAccount();
    expect((await putTopup(a, topupTx(a, "tx-top-7", { revoked: true }))).status).toBe(422);
    expect((await putTopup(a, topupTx(a, "tx-top-8", { product: "p.personal" }))).status).toBe(422);
    expect((await putTopup(a, topupTx(a, "tx-top-9", { bundle: "com.other.app" }))).status).toBe(422);
    expect((await putTopup(a, "garbage-garbage")).status).toBe(422);
    expect((await fetch(`${base}/v1/topups/apple`, { method: "PUT", headers: { ...staticH, ...json }, body: JSON.stringify({ signedTransaction: topupTx(a, "tx-top-10") }) })).status).toBe(403);
    expect((await fetch(`${base}/v1/topups/apple`, { method: "PUT", headers: { ...a.h, ...json }, body: "{}" })).status).toBe(400);
    expect((await pool.query("SELECT count(*)::int AS n FROM topups WHERE account_id = $1", [a.id])).rows[0].n).toBe(0);
  });
});

describe("POST /v1/apple/notifications", () => {
  const status = async (a: Acct) => (await me(a)).subscription?.status ?? null;

  it("rejects an invalid signature (400) and a body without a payload (400), needs no session", async () => {
    const bad = await fetch(`${base}/v1/apple/notifications`, { method: "POST", headers: json, body: JSON.stringify({ signedPayload: "not-a-signed-payload" }) });
    expect(bad.status).toBe(400);
    expect((await fetch(`${base}/v1/apple/notifications`, { method: "POST", headers: json, body: "{}" })).status).toBe(400);
  });

  it("walks a subscription's life: subscribed, renewal flag, upgrade, downgrade, grace, retry, renew, expire", async () => {
    const a = await newAccount();
    const orig = `life-${randomUUID()}`;
    const tx = (o: Partial<TxSpec> = {}): TxSpec => ({ orig, token: a.appAccountToken, ...o });

    expect((await notify({ type: "SUBSCRIBED", subtype: "INITIAL_BUY", tx: tx(), renewal: { willRenew: true } })).status).toBe(200);
    expect(await me(a)).toMatchObject({ tier: { id: "personal" }, subscription: { status: "active", willRenew: true } });

    await notify({ type: "DID_CHANGE_RENEWAL_STATUS", subtype: "AUTO_RENEW_DISABLED", tx: tx(), renewal: { willRenew: false } });
    expect((await me(a)).subscription).toMatchObject({ status: "active", willRenew: false });
    await notify({ type: "DID_CHANGE_RENEWAL_STATUS", subtype: "AUTO_RENEW_ENABLED", tx: tx(), renewal: { willRenew: true } });
    expect((await me(a)).subscription?.willRenew).toBe(true);

    // Upgrade: the transaction carries the new product, effective now.
    await notify({ type: "DID_CHANGE_RENEWAL_PREF", subtype: "UPGRADE", tx: tx({ product: "p.pro" }), renewal: { willRenew: true } });
    expect((await me(a)).tier?.id).toBe("pro");
    // Downgrade: the transaction still carries the current product; only the next one changes, so the tier stays until renewal.
    await notify({ type: "DID_CHANGE_RENEWAL_PREF", subtype: "DOWNGRADE", tx: tx({ product: "p.pro" }), renewal: { willRenew: true, next: "p.personal" } });
    expect((await me(a)).tier?.id).toBe("pro");
    expect((await pool.query("SELECT next_product_id FROM subscriptions WHERE original_transaction_id = $1", [orig])).rows[0].next_product_id).toBe("p.personal");
    await notify({ type: "DID_RENEW", tx: tx({ product: "p.personal" }), renewal: { willRenew: true } });
    expect((await me(a)).tier?.id).toBe("personal");
    expect((await pool.query("SELECT next_product_id FROM subscriptions WHERE original_transaction_id = $1", [orig])).rows[0].next_product_id).toBeNull();

    // A failed renewal: Apple's grace period keeps the plan, then billing retry ends it.
    await notify({ type: "DID_FAIL_TO_RENEW", subtype: "GRACE_PERIOD", tx: tx({ days: -1 }), renewal: { graceDays: 5 } });
    expect(await me(a)).toMatchObject({ tier: { id: "personal" }, subscription: { status: "grace" } });
    await notify({ type: "GRACE_PERIOD_EXPIRED", tx: tx({ days: -1 }) });
    expect(await me(a)).toMatchObject({ tier: null, subscription: { status: "billing_retry" } });
    expect((await me(a)).trial).not.toBeNull();
    await notify({ type: "DID_RENEW", tx: tx(), renewal: { willRenew: true } }); // the card works again
    expect(await status(a)).toBe("active");
    expect((await me(a)).tier?.id).toBe("personal");
    // A failed renewal without a grace period goes straight to billing retry.
    await notify({ type: "DID_FAIL_TO_RENEW", tx: tx({ days: -1 }) });
    expect(await me(a)).toMatchObject({ tier: null, subscription: { status: "billing_retry" } });
    await notify({ type: "DID_RENEW", tx: tx() });
    await notify({ type: "EXPIRED", subtype: "VOLUNTARY", tx: tx({ days: -1 }) });
    expect(await me(a)).toMatchObject({ tier: null, subscription: { status: "expired", willRenew: false } });
  });

  it("expiry ends the plan at the period end, not before: a cancelled plan runs to its end", async () => {
    const a = await newAccount();
    const orig = `cancel-${randomUUID()}`;
    await notify({ type: "SUBSCRIBED", tx: { orig, token: a.appAccountToken, days: 12 } });
    await notify({ type: "DID_CHANGE_RENEWAL_STATUS", subtype: "AUTO_RENEW_DISABLED", tx: { orig, token: a.appAccountToken, days: 12 }, renewal: { willRenew: false } });
    const m = await me(a);
    expect(m.tier?.id).toBe("personal");
    expect(new Date(m.subscription!.expiresAt).getTime()).toBeGreaterThan(Date.now() + 11 * DAY);
  });

  it("refund and revoke end the plan at once, even with period left", async () => {
    for (const type of ["REFUND", "REVOKE"]) {
      const a = await newAccount();
      const orig = `${type}-${randomUUID()}`;
      await notify({ type: "SUBSCRIBED", tx: { orig, token: a.appAccountToken, days: 25 } });
      expect((await me(a)).tier?.id).toBe("personal");
      await notify({ type, tx: { orig, token: a.appAccountToken, days: 25 } });
      const m = await me(a);
      expect(m.tier).toBeNull();
      expect(m.subscription).toMatchObject({ status: "revoked", willRenew: false });
      expect(new Date(m.subscription!.expiresAt).getTime()).toBeLessThanOrEqual(Date.now() + 1000);
      // An old copy of the transaction on a device must not bring the plan back.
      expect((await put(a, txStr({ orig, days: 25, token: a.appAccountToken }))).status).toBe(200);
      expect((await me(a)).tier).toBeNull();
    }
  });

  it("is idempotent by notificationUUID, and ignores a notification older than one already applied", async () => {
    const a = await newAccount();
    const orig = `idem-${randomUUID()}`;
    const tx: TxSpec = { orig, token: a.appAccountToken };
    await notify({ type: "SUBSCRIBED", tx });
    const uuid = randomUUID();
    const first = await notify({ uuid, type: "DID_CHANGE_RENEWAL_STATUS", subtype: "AUTO_RENEW_DISABLED", tx, renewal: { willRenew: false } });
    expect(first.status).toBe(200);
    await notify({ type: "DID_CHANGE_RENEWAL_STATUS", subtype: "AUTO_RENEW_ENABLED", tx, renewal: { willRenew: true } });
    expect((await me(a)).subscription?.willRenew).toBe(true);
    // Apple retries the first one: recorded once, applied once, nothing changes.
    const again = await notify({ uuid, type: "DID_CHANGE_RENEWAL_STATUS", subtype: "AUTO_RENEW_DISABLED", tx, renewal: { willRenew: false }, date: clock + 1000 });
    expect(again.status).toBe(200);
    expect((await pool.query("SELECT count(*)::int AS n FROM apple_notifications WHERE notification_uuid = $1", [uuid])).rows[0].n).toBe(1);
    expect((await me(a)).subscription?.willRenew).toBe(true);
    // Delivered late, signed earlier: ignored.
    await notify({ type: "EXPIRED", tx: { ...tx, days: -1 }, date: clock - 100000 });
    expect(await status(a)).toBe("active");
    // Concurrent delivery of one uuid: exactly one is applied.
    const u2 = randomUUID();
    const rs = await Promise.all([1, 2, 3].map(() => notify({ uuid: u2, type: "DID_RENEW", tx })));
    expect(rs.map((r) => r.status)).toEqual([200, 200, 200]);
    expect((await pool.query("SELECT count(*)::int AS n FROM apple_notifications WHERE notification_uuid = $1", [u2])).rows[0].n).toBe(1);
  });

  it("accepts unknown types and a notification without a transaction (200), recording them", async () => {
    const uuid = randomUUID();
    expect((await notify({ uuid, type: "SOMETHING_NEW", subtype: "X", tx: { orig: `u-${randomUUID()}` } })).status).toBe(200);
    expect((await notify({ type: "TEST", tx: null })).status).toBe(200);
    expect((await pool.query("SELECT type FROM apple_notifications WHERE notification_uuid = $1", [uuid])).rows[0].type).toBe("SOMETHING_NEW");
    expect((await pool.query("SELECT count(*)::int AS n FROM subscriptions WHERE original_transaction_id LIKE 'u-%'")).rows[0].n).toBe(0); // an unknown type changes nothing
  });

  it("stores a subscription whose account is not known yet, and attaches it when the app registers the transaction", async () => {
    const orig = `unattached-${randomUUID()}`;
    await notify({ type: "SUBSCRIBED", tx: { orig, token: randomUUID() } }); // a token no account has
    const row = (await pool.query("SELECT account_id, status FROM subscriptions WHERE original_transaction_id = $1", [orig])).rows[0];
    expect(row).toEqual({ account_id: null, status: "active" });
    // A later notification without the token is still unattached; renewals update the row.
    await notify({ type: "DID_RENEW", tx: { orig } });
    expect((await pool.query("SELECT account_id FROM subscriptions WHERE original_transaction_id = $1", [orig])).rows[0].account_id).toBeNull();
    const a = await newAccount();
    expect((await me(a)).tier).toBeNull();
    expect((await put(a, txStr({ orig }))).status).toBe(200);
    expect(await me(a)).toMatchObject({ tier: { id: "personal" }, subscription: { status: "active" } });
    // From then on notifications find the account by the bound transaction, with or without a token.
    await notify({ type: "REFUND", tx: { orig } });
    expect((await me(a)).tier).toBeNull();
  });

  it("finds the account by appAccountToken before it has registered anything", async () => {
    const a = await newAccount();
    const orig = `bytoken-${randomUUID()}`;
    await notify({ type: "SUBSCRIBED", tx: { orig, token: a.appAccountToken, product: "p.business" } });
    expect((await pool.query("SELECT account_id FROM subscriptions WHERE original_transaction_id = $1", [orig])).rows[0].account_id).toBe(a.id);
    expect((await me(a)).tier?.id).toBe("business");
    // ... and the app's later PUT of the same transaction keeps what the notifications said.
    await notify({ type: "DID_FAIL_TO_RENEW", subtype: "GRACE_PERIOD", tx: { orig, token: a.appAccountToken, days: -1 }, renewal: { graceDays: 4 } });
    expect((await put(a, txStr({ orig, token: a.appAccountToken, days: -1 }))).status).toBe(200);
    expect(await status(a)).toBe("grace");
  });

  it("the plan covers every device of the account", async () => {
    const a = await newAccount();
    await subscribe(a, "p.pro");
    const second = await fetch(`${base}/v1/auth/dev`, { method: "POST", headers: json, body: JSON.stringify({ email: (await me(a)).account.email }) });
    const other = { ...a, h: { Authorization: `Bearer ${((await second.json()) as { token: string }).token}` } };
    expect((await me(other)).tier?.id).toBe("pro");
  });
});
