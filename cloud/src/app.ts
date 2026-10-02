import { createWriteStream } from "node:fs";
import { mkdir, rm } from "node:fs/promises";
import path from "node:path";
import { pipeline } from "node:stream/promises";
import type { IncomingMessage } from "node:http";
import Busboy from "busboy";
import { OpenAPIHono, createRoute, z } from "@hono/zod-openapi";
import { randomUUID } from "node:crypto";
import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import { authMiddleware, clientIp, createInstall, hashIp, type AuthVars } from "./auth.js";
import { AppleSignedDataVerifier, InvalidTransaction, bindEntitlement, type AppleVerifier } from "./entitlements.js";
import { checkRate, pruneRate, recordRate } from "./ratelimit.js";
import { dailyCostUsd, decide, estimateSeconds, inflightSeconds, planState, secondsToUtcMidnight } from "./quota.js";
import { httpMetrics } from "./metrics.js";
import { log } from "./log.js";
import { readyHandler } from "./ready.js";
import { JobRequest, JobState, Outcome, ResultLine } from "./types.js";

type Env = { Variables: AuthVars; Bindings: { incoming: IncomingMessage } };

const Id = z.object({ id: z.string().uuid() });
const err = (description: string) => ({ description, content: { "application/json": { schema: z.object({ error: z.string() }) } } });

const statusRoute = createRoute({
  method: "get",
  path: "/v1/jobs/{id}",
  request: { params: Id },
  responses: {
    200: { description: "Progress", content: { "application/json": { schema: z.object({ status: JobState, transcribedUntil: z.number() }) } } },
    404: err("No such job"),
  },
});
const resultRoute = createRoute({
  method: "get",
  path: "/v1/jobs/{id}/result",
  request: { params: Id },
  responses: {
    200: { description: "Transcript and outcome", content: { "application/json": { schema: z.object({ transcript: z.array(ResultLine), outcome: Outcome }) } } },
    404: err("No such job"),
    409: err("Not done yet, or failed"),
  },
});
const deleteRoute = createRoute({
  method: "delete",
  path: "/v1/jobs/{id}",
  request: { params: Id },
  responses: { 204: { description: "Deleted" }, 404: err("No such job") },
});

/** Streams the multipart body to disk: audio can be hundreds of MB and must not sit in memory. */
function receive(req: IncomingMessage, dest: string, maxBytes: number): Promise<{ metadata: unknown; bytes: number }> {
  return new Promise((resolve, reject) => {
    const bb = Busboy({ headers: req.headers, limits: { files: 1, fileSize: maxBytes, fields: 2 } });
    let metadata: string | undefined;
    let wrote: Promise<void> | undefined;
    let bytes = 0;
    let tooBig = false;
    bb.on("field", (name, v) => name === "metadata" && (metadata = v));
    bb.on("file", (name, stream) => {
      if (name !== "audio") return void stream.resume();
      stream.on("data", (d: Buffer) => (bytes += d.length));
      stream.on("limit", () => (tooBig = true));
      wrote = pipeline(stream, createWriteStream(dest));
    });
    bb.on("error", reject);
    bb.on("close", async () => {
      try {
        await wrote;
        if (tooBig) return reject(Object.assign(new Error("The audio file is too large"), { status: 413 }));
        if (!wrote || bytes === 0) return reject(Object.assign(new Error("Send the audio as multipart field 'audio'"), { status: 400 }));
        if (!metadata) return reject(Object.assign(new Error("Send multipart field 'metadata' (JSON)"), { status: 400 }));
        resolve({ metadata: JSON.parse(metadata), bytes });
      } catch (e) {
        reject(Object.assign(e as Error, { status: 400 }));
      }
    });
    req.pipe(bb);
  });
}

export interface AppDeps {
  /** Injected in tests. Default: built from APPLE_* config, or none (PUT /v1/entitlements/apple then answers 503). */
  apple?: AppleVerifier | null;
  now?: () => Date;
}

const InstallBody = z.object({ platform: z.enum(["ios", "ipados", "macos", "watchos"]), appVersion: z.string().min(1).max(40) });
const EntitlementBody = z.object({ signedTransaction: z.string().min(10).max(20000) });

export function createApp(pool: Pool, cfg: Config, deps: AppDeps = {}) {
  const app = new OpenAPIHono<Env>();
  const now = deps.now ?? (() => new Date());
  let apple: AppleVerifier | null = deps.apple ?? null;
  if (deps.apple === undefined && cfg.APPLE_ROOT_CERTS_DIR) {
    try {
      apple = new AppleSignedDataVerifier(cfg);
    } catch (e) {
      log("error", "apple_verifier_unavailable", { error: (e as Error).message });
    }
  }
  const productIds = new Set(cfg.APPLE_PRODUCT_IDS.split(",").map((x) => x.trim()).filter(Boolean));

  // Request id + one structured log line per request. Never logs headers, bodies or query strings.
  app.use("*", async (c, next) => {
    const rid = randomUUID();
    c.set("requestId", rid);
    c.header("X-Request-Id", rid);
    const t0 = Date.now();
    await next();
    log("info", "req", { rid, method: c.req.method, path: c.req.path.replace(/[0-9a-f-]{36}/g, ":id"), status: c.res.status, ms: Date.now() - t0 });
  });
  app.use("*", httpMetrics);

  app.get("/health", (c) => c.json({ ok: true }));
  // Readiness: database, ffmpeg, DATA_DIR; 503 while draining. See ready.ts.
  app.get("/ready", readyHandler(pool, cfg.DATA_DIR));

  // Unauthenticated, per-IP rate limited. The token is returned once and only its hash is stored.
  app.post("/v1/installs", async (c) => {
    const body = InstallBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {platform, appVersion}" }, 400);
    const key = `ip:${hashIp(clientIp(c, cfg), cfg.IP_HASH_SALT)}`;
    const rate = await checkRate(pool, key, cfg.IP_INSTALLS_PER_DAY, 86400, now());
    if (!rate.ok) {
      c.header("Retry-After", String(rate.retryAfter));
      return c.json({ error: "Too many installs from this network. Try again later." }, 429);
    }
    await recordRate(pool, key, now());
    pruneRate(pool).catch(() => {});
    const created = await createInstall(pool, body.data.platform, body.data.appVersion);
    return c.json(created, 201);
  });

  app.use("/v1/*", authMiddleware(pool, cfg));

  app.get("/v1/me", async (c) => {
    const installId = c.get("installId");
    if (!installId) return c.json({ error: "Static API keys have no install" }, 403);
    const st = await planState(pool, cfg, installId, now());
    return c.json({
      installId,
      plan: st.plan,
      usage: { audioSeconds: st.usedSeconds, limitSeconds: st.limitSeconds, periodStart: st.periodStart?.toISOString() ?? null, periodEnd: st.periodEnd?.toISOString() ?? null },
      trial: st.trialSecondsLeft === null ? null : { secondsLeft: st.trialSecondsLeft },
    });
  });

  app.put("/v1/entitlements/apple", async (c) => {
    const installId = c.get("installId");
    if (!installId) return c.json({ error: "Static API keys have no install" }, 403);
    const body = EntitlementBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {signedTransaction}" }, 400);
    if (!apple) return c.json({ error: "Apple verification is not configured on this server" }, 503);
    let tx;
    try {
      tx = await apple.verify(body.data.signedTransaction);
    } catch (e) {
      if (!(e instanceof InvalidTransaction)) log("error", "apple_verify_error", { rid: c.get("requestId") });
      return c.json({ error: "Invalid transaction" }, 422);
    }
    if (tx.bundleId !== cfg.APPLE_BUNDLE_ID || !productIds.has(tx.productId)) return c.json({ error: "Transaction is for another app or product" }, 422);
    const r = await bindEntitlement(pool, installId, tx, now());
    if (!r.ok) return c.json({ error: "This subscription is already used by another install" }, 409);
    return c.json({ plan: r.plan, expiresAt: r.expiresAt }, 200);
  });

  // Erases the install: jobs (and any audio still on disk), usage, the entitlement binding, the install row.
  app.delete("/v1/installs/me", async (c) => {
    const installId = c.get("installId");
    if (!installId) return c.json({ error: "Static API keys have no install" }, 403);
    const { rows } = await pool.query<{ id: string }>("DELETE FROM jobs WHERE install_id = $1 RETURNING id", [installId]);
    for (const r of rows) await rm(path.join(cfg.DATA_DIR, r.id), { recursive: true, force: true });
    await pool.query("DELETE FROM rate_events WHERE key = $1", [`jobs:${installId}`]);
    await pool.query("DELETE FROM installs WHERE id = $1", [installId]); // cascades usage and entitlement
    return c.body(null, 204);
  });

  app.post("/v1/jobs", async (c) => {
    const installId = c.get("installId");
    // Cheap checks first, from headers only, before a byte of audio is read.
    const len = Number(c.req.header("content-length"));
    if (!Number.isFinite(len) || len <= 0) return c.json({ error: "Content-Length is required" }, 411);
    if (len > cfg.MAX_UPLOAD_BYTES) return c.json({ error: "The audio file is too large" }, 413);
    if (cfg.DAILY_COST_LIMIT_USD > 0 && (await dailyCostUsd(pool, now())) >= cfg.DAILY_COST_LIMIT_USD) {
      c.header("Retry-After", String(secondsToUtcMidnight(now())));
      return c.json({ error: "Skjald Cloud is at capacity right now. Try again later.", code: "capacity" }, 503);
    }
    const est = estimateSeconds(len, cfg);
    if (installId) {
      const rate = await checkRate(pool, `jobs:${installId}`, cfg.INSTALL_JOBS_PER_HOUR, 3600, now());
      if (!rate.ok) {
        c.header("Retry-After", String(rate.retryAfter));
        return c.json({ error: "Too many recordings in the last hour" }, 429);
      }
      const d = decide(await planState(pool, cfg, installId, now()), est, await inflightSeconds(pool, installId));
      if (!d.ok) return c.json({ error: d.error, code: d.code }, d.status);
    }
    const id = randomUUID();
    const dir = path.join(cfg.DATA_DIR, id);
    await mkdir(dir, { recursive: true });
    const audio = path.join(dir, "upload");
    try {
      const { metadata } = await receive(c.env.incoming, audio, cfg.MAX_UPLOAD_BYTES);
      const parsed = JobRequest.safeParse(metadata);
      if (!parsed.success) throw Object.assign(new Error(parsed.error.issues[0]?.message ?? "Bad metadata"), { status: 400 });
      await pool.query("INSERT INTO jobs (id, app_id, install_id, est_seconds, request, audio_path) VALUES ($1,$2,$3,$4,$5,$6)", [id, c.get("appId"), installId, est, JSON.stringify(parsed.data), audio]);
      if (installId) await recordRate(pool, `jobs:${installId}`, now());
      return c.json({ jobId: id }, 202);
    } catch (e) {
      await rm(dir, { recursive: true, force: true });
      const status = ((e as { status?: number }).status ?? 500) as 400 | 413 | 500;
      return c.json({ error: status === 500 ? "Upload failed" : (e as Error).message }, status);
    }
  });

  const owned = (id: string, appId: string) =>
    pool.query("SELECT status, transcribed_until, transcript, outcome, error, audio_path FROM jobs WHERE id = $1 AND app_id = $2", [id, appId]).then((r) => r.rows[0]);

  app.openapi(statusRoute, async (c) => {
    const row = await owned(c.req.valid("param").id, c.get("appId"));
    if (!row) return c.json({ error: "No such job" }, 404);
    return c.json({ status: row.status as JobState, transcribedUntil: row.transcribed_until as number }, 200);
  });

  app.openapi(resultRoute, async (c) => {
    const row = await owned(c.req.valid("param").id, c.get("appId"));
    if (!row) return c.json({ error: "No such job" }, 404);
    if (row.status !== "done") return c.json({ error: row.status === "failed" ? `Failed: ${row.error}` : "Not done yet" }, 409);
    return c.json({ transcript: row.transcript, outcome: row.outcome }, 200);
  });

  app.openapi(deleteRoute, async (c) => {
    const { id } = c.req.valid("param");
    const { rowCount } = await pool.query("DELETE FROM jobs WHERE id = $1 AND app_id = $2", [id, c.get("appId")]);
    if (!rowCount) return c.json({ error: "No such job" }, 404);
    await rm(path.join(cfg.DATA_DIR, id), { recursive: true, force: true });
    return c.body(null, 204);
  });

  app.doc("/openapi.json", { openapi: "3.0.0", info: { title: "Skjald Cloud", version: "0.1.0" } });
  return app;
}
