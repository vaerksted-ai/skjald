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
import { authMiddleware } from "./auth.js";
import { AppleSignedDataVerifier, type AppleVerifier } from "./entitlements.js";
import { checkRate, pruneRate, recordRate } from "./ratelimit.js";
import { dailyCostUsd, estimateSeconds, secondsToUtcMidnight } from "./quota.js";
import { abandonReservedJob, reserveJob, startReservedJob } from "./usage.js";
import { httpMetrics } from "./metrics.js";
import { log } from "./log.js";
import type { Ctx, Env } from "./context.js";
import { registerAuthRoutes } from "./routes/auth.js";
import { registerAppleNotificationRoutes } from "./routes/appleNotifications.js";
import { registerAccountRoutes } from "./routes/accounts.js";
import { registerBillingRoutes } from "./routes/billing.js";
import { registerOutcomeRoutes } from "./routes/outcomes.js";
import { registerDeviceRoutes } from "./routes/devices.js";
import { registerModelRoutes } from "./routes/models.js";
import { registerSyncRoutes } from "./routes/sync.js";
import { registerStripeBillingRoutes, registerStripePricesRoute, registerStripeWebhookRoute } from "./routes/stripe.js";
import { StripeClient } from "./stripe.js";
import { readyHandler } from "./ready.js";
import { clientVersionMiddleware } from "./middleware/clientVersion.js";
import { corsMiddleware } from "./middleware/cors.js";
import { instanceIdOf } from "./instance.js";
import { deleteJob } from "./retention.js";
import { requestCancel } from "./worker.js";
import { JobRequest, JobState, Outcome, ResultLine, SpeakerResult, Transcription } from "./types.js";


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
    200: { description: "Transcript and outcome", content: { "application/json": { schema: z.object({ transcript: z.array(ResultLine), outcome: Outcome, speakers: z.array(SpeakerResult), transcription: Transcription.optional() }) } } },
    404: err("No such job"),
    409: err("Not done yet, failed, or cancelled"),
    410: err("The result was deleted (retention or DELETE); only the usage record remains"),
  },
});
const deleteRoute = createRoute({
  method: "delete",
  path: "/v1/jobs/{id}",
  request: { params: Id },
  responses: { 204: { description: "Cancelled (queued or running) or content deleted (finished); the usage record stays" }, 404: err("No such job") },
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
  /** Sign in with Apple identity-token verifier and the code mailer (accounts). Defaults are built from config. */
  appleIdentity?: import("./appleSignIn.js").AppleIdentityVerifier;
  googleIdentity?: import("./googleSignIn.js").GoogleIdentityVerifier;
  mailer?: import("./mailer.js").Mailer;
  appleTokens?: import("./appleRevoke.js").AppleTokenClient;
  /** Stripe client; tests inject a fake. Default: built from STRIPE_SECRET_KEY. */
  stripe?: import("./stripe.js").StripeClient;
}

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

  // First, so a browser preflight is answered before auth. A no-op unless CORS_ALLOWED_ORIGINS is set.
  app.use("*", corsMiddleware(cfg));

  // Request id + one structured log line per request. Never logs headers, bodies or query strings.
  app.use("*", async (c, next) => {
    const rid = randomUUID();
    c.set("requestId", rid);
    c.header("X-Request-Id", rid);
    // Browsers that reach the API over https keep using https for a year. Only sent by the API host itself (no includeSubDomains, no preload).
    c.header("Strict-Transport-Security", "max-age=31536000");
    const t0 = Date.now();
    await next();
    log("info", "req", { rid, method: c.req.method, path: c.req.path.replace(/[0-9a-f-]{36}/g, ":id"), status: c.res.status, ms: Date.now() - t0 });
  });
  app.use("*", httpMetrics);
  // API version header on every response; 426 for a client below the minimum. After the request id, before auth (so it also answers a stale client that cannot sign in).
  app.use("*", clientVersionMiddleware(cfg));

  app.get("/health", (c) => c.json({ ok: true }));
  // Readiness: database, ffmpeg, DATA_DIR; 503 while draining. See ready.ts.
  app.get("/ready", readyHandler(pool, cfg.DATA_DIR));

  // Route modules, one per concern (see src/routes). Public ones first: they are reached without a session.
  const ctx: Ctx = {
    pool,
    cfg,
    now,
    apple,
    appleIdentity: deps.appleIdentity,
    googleIdentity: deps.googleIdentity,
    mailer: deps.mailer,
    appleTokens: deps.appleTokens,
    stripe: deps.stripe ?? (cfg.STRIPE_SECRET_KEY ? new StripeClient(cfg.STRIPE_SECRET_KEY) : undefined),
  };
  registerAuthRoutes(app, ctx);
  registerAppleNotificationRoutes(app, ctx);
  registerStripeWebhookRoute(app, ctx);
  registerStripePricesRoute(app, ctx);

  app.use("/v1/*", authMiddleware(pool, cfg, now));

  registerAccountRoutes(app, ctx);
  registerBillingRoutes(app, ctx);
  registerStripeBillingRoutes(app, ctx);
  registerOutcomeRoutes(app, ctx);
  registerDeviceRoutes(app, ctx);
  registerModelRoutes(app, ctx);
  // Sync (contract v4): not mounted at all unless SYNC_ENABLED=1, so a deploy with it off changes nothing.
  if (cfg.SYNC_ENABLED === "1") registerSyncRoutes(app, ctx);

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
    }
    // Tiers are counted in words (tiers.ts, usage.ts): reserve an estimate now, BEFORE the upload is accepted and atomically with the check,
    // so parallel uploads see each other's reservations. The real count replaces it at `done`.
    // A static key has no account and bypasses this; an anonymous install (legacy, ALLOW_ANONYMOUS_INSTALLS) has no plan.
    const id = randomUUID();
    const accountId = c.get("accountId");
    let reserved = false;
    if (accountId) {
      const d = await reserveJob(pool, cfg, { id, appId: c.get("appId"), installId: installId ?? null, accountId, audioSeconds: est, instanceId: instanceIdOf(cfg) }, now());
      if (!d.ok) return c.json({ error: d.error, code: d.code, tier: d.tier, resetsAt: d.resetsAt }, d.status);
      reserved = true;
    } else if (installId) return c.json({ error: "Sign in to use Skjald Cloud", code: "no_plan" }, 402);
    const dir = path.join(cfg.DATA_DIR, id);
    const audio = path.join(dir, "upload");
    try {
      await mkdir(dir, { recursive: true });
      const { metadata } = await receive(c.env.incoming, audio, cfg.MAX_UPLOAD_BYTES);
      const parsed = JobRequest.safeParse(metadata);
      if (!parsed.success) throw Object.assign(new Error(parsed.error.issues[0]?.message ?? "Bad metadata"), { status: 400 });
      // The rate event first: once the job is queued nothing may throw, because the catch below can no longer take a queued job back.
      if (installId) await recordRate(pool, `jobs:${installId}`, now());
      if (reserved) {
        if (!(await startReservedJob(pool, id, parsed.data, audio))) throw Object.assign(new Error("The upload took too long; send it again"), { status: 500 });
      } else await pool.query("INSERT INTO jobs (id, app_id, install_id, account_id, est_seconds, reserved_words, request, audio_path, locked_by) VALUES ($1,$2,$3,$4,$5,0,$6,$7,$8)", [id, c.get("appId"), installId, null, est, JSON.stringify(parsed.data), audio, instanceIdOf(cfg)]);
      return c.json({ jobId: id }, 202);
    } catch (e) {
      await rm(dir, { recursive: true, force: true });
      if (reserved) await abandonReservedJob(pool, id).catch((err) => log("error", "abandon_reservation_failed", { id, error: (err as Error).message }));
      const status = ((e as { status?: number }).status ?? 500) as 400 | 413 | 500;
      return c.json({ error: status === 500 ? "Upload failed" : (e as Error).message }, status);
    }
  });

  const owned = (id: string, appId: string) =>
    pool.query("SELECT status, transcribed_until, transcript, outcome, speakers, error, audio_path, content_purged_at, transcribed_by, model FROM jobs WHERE id = $1 AND app_id = $2", [id, appId]).then((r) => r.rows[0]);

  app.openapi(statusRoute, async (c) => {
    const row = await owned(c.req.valid("param").id, c.get("appId"));
    if (!row) return c.json({ error: "No such job" }, 404);
    return c.json({ status: row.status as JobState, transcribedUntil: row.transcribed_until as number }, 200);
  });

  app.openapi(resultRoute, async (c) => {
    const row = await owned(c.req.valid("param").id, c.get("appId"));
    if (!row) return c.json({ error: "No such job" }, 404);
    if (row.content_purged_at && row.status !== "cancelled" && row.status !== "failed") return c.json({ error: "The result was deleted" }, 410);
    if (row.status !== "done") return c.json({ error: row.status === "failed" ? `Failed: ${row.error}` : row.status === "cancelled" ? "Cancelled" : "Not done yet" }, 409);
    // Additive (older apps ignore it): present only when the Danish engine was in play, so every other job answers as before.
    const transcription = row.transcribed_by ? { engine: row.transcribed_by as "hviske" | "provider" | "mixed", model: row.model as string | null } : undefined;
    return c.json({ transcript: row.transcript, outcome: row.outcome, speakers: row.speakers ?? [], ...(transcription ? { transcription } : {}) }, 200);
  });

  app.openapi(deleteRoute, async (c) => {
    const { id } = c.req.valid("param");
    // Queued: cancelled at once. Running: cancelled at the next chunk boundary or in-flight call. Finished: content purged, ledger row kept (retention.ts).
    const r = await deleteJob(pool, cfg, id, c.get("appId"), requestCancel);
    if (r === "none") return c.json({ error: "No such job" }, 404);
    return c.body(null, 204);
  });

  app.doc("/openapi.json", { openapi: "3.0.0", info: { title: "Skjald Cloud", version: "0.1.0" } });
  return app;
}
