import http from "node:http";
import { statfs } from "node:fs/promises";
import type { MiddlewareHandler } from "hono";
import { routePath } from "hono/route";
import client from "prom-client";
import type { Pool } from "./db.js";
import { log } from "./log.js";
import { dailyCostUsd } from "./quota.js";

/**
 * Prometheus metrics. Everything lives in one private registry (not prom-client's global one), so
 * tests can read it and nothing leaks between imports.
 *
 * Label discipline (the dashboards and alerts in cloud/deploy/observability select on these names):
 *   - `model` and `language` are bounded by TRANSCRIBE_ROUTES, so they are safe labels. A missing
 *     value becomes "unknown", never an empty string (an empty label is no label in PromQL).
 *   - HTTP `route` is the registered pattern (/v1/jobs/:id), never the raw URL, and never carries
 *     a job id, account id or token.
 *   - Nothing here is keyed by user, install or job id.
 */
export const registry = new client.Registry();
registry.setDefaultLabels({ service: "skjald-cloud" });
client.collectDefaultMetrics({ register: registry });

const unknown = (v: string | null | undefined) => (v && v.length ? v : "unknown");

export const jobsTotal = new client.Counter({
  name: "skjald_jobs_total",
  help: "Jobs that reached a final state in this process.",
  labelNames: ["status", "model", "language"] as const,
  registers: [registry],
});
export const audioSecondsTotal = new client.Counter({
  name: "skjald_audio_seconds_total",
  help: "Seconds of audio transcribed by finished jobs.",
  labelNames: ["model", "language"] as const,
  registers: [registry],
});
export const costUsdTotal = new client.Counter({
  name: "skjald_cost_usd_total",
  help: "Upstream cost in USD of finished jobs (transcription plus outcome). Rolling 24 h spend is increase() of this.",
  labelNames: ["model", "language"] as const,
  registers: [registry],
});
export const fallbacksTotal = new client.Counter({
  name: "skjald_route_fallbacks_total",
  help: "Chunks that fell back from a language-specific route to the default model.",
  labelNames: ["route"] as const,
  registers: [registry],
});
export const upstreamRequests = new client.Counter({
  name: "skjald_upstream_requests_total",
  help: "Requests to an upstream model server, one per attempt. status is the HTTP code, or timeout / network_error.",
  labelNames: ["upstream", "op", "status"] as const,
  registers: [registry],
});
export const upstreamDuration = new client.Histogram({
  name: "skjald_upstream_duration_seconds",
  help: "Latency of one upstream attempt. op=transcribe is the speech-to-text latency per chunk.",
  labelNames: ["upstream", "op"] as const,
  buckets: [0.5, 1, 2, 5, 10, 20, 40, 60, 90],
  registers: [registry],
});
export const httpDuration = new client.Histogram({
  name: "skjald_http_request_duration_seconds",
  help: "Public HTTP request latency by route pattern.",
  labelNames: ["method", "route", "status"] as const,
  buckets: [0.005, 0.025, 0.1, 0.5, 1, 5, 30, 120],
  registers: [registry],
});
export const pushTotal = new client.Counter({
  name: "skjald_push_total",
  help: "APNs notifications by result: sent, failed, invalid_token (token deleted), skipped (push off or no device).",
  labelNames: ["result"] as const,
  registers: [registry],
});
export const diarizeSeconds = new client.Histogram({
  name: "skjald_diarize_seconds",
  help: "Wall time of one speaker diarization run (worker process, whole audio).",
  buckets: [5, 15, 30, 60, 120, 300, 600, 1200],
  registers: [registry],
});
export const workerHeartbeat = new client.Gauge({
  name: "skjald_worker_last_poll_timestamp_seconds",
  help: "Unix time of the worker loop's last pass. Stale while jobs are queued means a stuck worker.",
  registers: [registry],
});
export const jobsInFlight = new client.Gauge({
  name: "skjald_jobs_in_flight",
  help: "Jobs this process is running right now.",
  registers: [registry],
});
export const jobsRunning = new client.Gauge({
  name: "skjald_jobs_running",
  help: "Jobs this instance is running right now (at most WORKER_CONCURRENCY).",
  registers: [registry],
});
export const jobLeaseExpiredTotal = new client.Counter({
  name: "skjald_job_lease_expired_total",
  help: "Running jobs found with an expired lease: requeued at startup by their own instance, or failed as instance_lost after ORPHAN_FAIL_AFTER_MINUTES.",
  registers: [registry],
});
export const jobsCancelledTotal = new client.Counter({
  name: "skjald_jobs_cancelled_total",
  help: "Jobs cancelled by the client (queued or running).",
  registers: [registry],
});
new client.Gauge({
  name: "skjald_build_info",
  help: "Constant 1, labelled with the build.",
  labelNames: ["version", "commit"] as const,
  registers: [registry],
}).set({ version: process.env.npm_package_version ?? "0.1.0", commit: process.env.SOURCE_COMMIT ?? "unknown" }, 1);

/** Called by the worker when a job reaches done or failed. */
export function recordJob(o: { status: "done" | "failed"; model?: string | null; language?: string | null; audioSeconds?: number | null; costUsd?: number }): void {
  const model = unknown(o.model);
  const language = unknown(o.language);
  jobsTotal.inc({ status: o.status, model, language });
  if (o.status === "done" && o.audioSeconds) audioSecondsTotal.inc({ model, language }, o.audioSeconds);
  if (o.costUsd && o.costUsd > 0) costUsdTotal.inc({ model, language }, o.costUsd);
}

/** Times one upstream attempt. `status` is a number, or a word for no response. */
export function recordUpstream(upstream: string, op: string, status: number | "timeout" | "network_error", seconds: number): void {
  upstreamRequests.inc({ upstream, op, status: String(status) });
  upstreamDuration.observe({ upstream, op }, seconds);
}

/** Hono middleware. Wire with `app.use("*", httpMetrics)` before the routes. */
export const httpMetrics: MiddlewareHandler = async (c, next) => {
  const start = process.hrtime.bigint();
  try {
    await next();
  } finally {
    const seconds = Number(process.hrtime.bigint() - start) / 1e9;
    let route = "unmatched";
    try {
      const p = routePath(c, -1);
      if (p && p !== "*" && p !== "/*") route = p;
    } catch {
      /* no matched route */
    }
    httpDuration.observe({ method: c.req.method, route, status: String(c.res.status) }, seconds);
  }
};

const KNOWN_STATUSES = ["queued", "transcribing", "writing", "done", "failed", "cancelled"];
const STORES = ["stripe", "apple"];

/**
 * Weekly launch counts, read at scrape time. Counts only: no label but `store`, nothing keyed by account, email or job id.
 * "7d" is a rolling window ending at the scrape. A failed query logs a warning and leaves the gauge at its last value.
 *
 * Which table each count reads:
 *   - accounts: `accounts` (created_at).
 *   - active accounts, jobs, words: `usage_words`, one row per finished job, kept after the jobs row's content expires
 *     and removed only with its account. NOT `jobs`, whose finished rows are a rolling window. A job counts when it reaches
 *     `done` for an account (failed, cancelled and static-key jobs write no row).
 *   - subscriptions: `subscriptions` (created_at), every row whatever its status, by `provider` (apple, stripe).
 *   - top-ups: `topups` (created_at), every row including refunded ones.
 */
function registerCountGauges(pool: Pool): void {
  const WINDOW = "now() - interval '7 days'";
  const scalar = (name: string, help: string, sql: string) =>
    new client.Gauge({
      name,
      help,
      registers: [registry],
      async collect() {
        try {
          const { rows } = await pool.query<{ n: string }>(sql);
          this.set(Number(rows[0]?.n ?? 0));
        } catch (e) {
          log("warn", "metrics_db_error", { gauge: name, error: (e as Error).message });
        }
      },
    });
  const byStore = (name: string, help: string, where: string) =>
    new client.Gauge({
      name,
      help,
      labelNames: ["store"] as const,
      registers: [registry],
      async collect() {
        try {
          const { rows } = await pool.query<{ store: string; n: string }>(`SELECT provider AS store, count(*)::text AS n FROM subscriptions ${where} GROUP BY provider`);
          this.reset();
          for (const s of STORES) this.set({ store: s }, 0);
          for (const r of rows) this.set({ store: r.store }, Number(r.n));
        } catch (e) {
          log("warn", "metrics_db_error", { gauge: name, error: (e as Error).message });
        }
      },
    });
  scalar("skjald_accounts_total", "Accounts that exist (reads accounts).", "SELECT count(*)::text AS n FROM accounts");
  scalar("skjald_accounts_created_7d", "Accounts created in the last 7 days (reads accounts.created_at).", `SELECT count(*)::text AS n FROM accounts WHERE created_at >= ${WINDOW}`);
  scalar(
    "skjald_accounts_active_7d",
    "Accounts with at least one finished job in the last 7 days (reads usage_words, not jobs).",
    `SELECT count(DISTINCT account_id)::text AS n FROM usage_words WHERE counted_at >= ${WINDOW}`,
  );
  scalar("skjald_jobs_finished_7d", "Jobs finished (done) for an account in the last 7 days (reads usage_words, not jobs).", `SELECT count(*)::text AS n FROM usage_words WHERE counted_at >= ${WINDOW}`);
  scalar("skjald_words_7d", "Words of those jobs (reads usage_words.words).", `SELECT COALESCE(sum(words), 0)::text AS n FROM usage_words WHERE counted_at >= ${WINDOW}`);
  byStore("skjald_subscriptions_total", "Subscription rows ever created, by store (reads subscriptions.provider), whatever their status.", "");
  byStore("skjald_subscriptions_created_7d", "Subscription rows created in the last 7 days, by store (reads subscriptions.created_at).", `WHERE created_at >= ${WINDOW}`);
  scalar("skjald_topups_total", "Top-ups ever bought, refunded ones included (reads topups).", "SELECT count(*)::text AS n FROM topups");
  scalar("skjald_topups_created_7d", "Top-ups bought in the last 7 days (reads topups.created_at).", `SELECT count(*)::text AS n FROM topups WHERE created_at >= ${WINDOW}`);
}

/**
 * Gauges that are read from the database or the disk at scrape time (`collect`), so they are
 * always current and cost nothing between scrapes. Registered once by startMetricsServer.
 */
function registerScrapeTimeGauges(pool: Pool, dataDir: string, dailyCostLimitUsd: number): void {
  new client.Gauge({
    name: "skjald_jobs_by_status",
    help: "Jobs currently in the table, by status (results expire after RESULT_TTL_HOURS, so done/failed are a window, not a total).",
    labelNames: ["status"] as const,
    registers: [registry],
    async collect() {
      this.reset();
      for (const s of KNOWN_STATUSES) this.set({ status: s }, 0);
      try {
        const { rows } = await pool.query<{ status: string; n: string }>("SELECT status, count(*)::text AS n FROM jobs GROUP BY status");
        for (const r of rows) this.set({ status: r.status }, Number(r.n));
      } catch (e) {
        log("warn", "metrics_db_error", { error: (e as Error).message });
      }
    },
  });
  new client.Gauge({
    name: "skjald_oldest_queued_age_seconds",
    help: "Age of the oldest queued job; 0 when the queue is empty. The queue-stuck alert reads this.",
    registers: [registry],
    async collect() {
      try {
        const { rows } = await pool.query<{ age: string | null }>("SELECT extract(epoch FROM now() - min(created_at))::text AS age FROM jobs WHERE status = 'queued'");
        this.set(Number(rows[0]?.age ?? 0));
      } catch {
        /* skjald_jobs_by_status already logged the database problem */
      }
    },
  });
  new client.Gauge({
    name: "skjald_cost_usd_today",
    help: "Upstream spend so far this UTC day, read from the same daily_cost row the service's own limit uses.",
    registers: [registry],
    async collect() {
      try {
        this.set(await dailyCostUsd(pool));
      } catch {
        /* skjald_jobs_by_status already logged the database problem */
      }
    },
  });
  registerCountGauges(pool);
  new client.Gauge({
    name: "skjald_daily_cost_limit_usd",
    help: "DAILY_COST_LIMIT_USD as configured, so alert rules need no hard-coded number.",
    registers: [registry],
  }).set(dailyCostLimitUsd);
  const disk = (name: string, help: string, pick: (s: { bsize: number; blocks: number; bavail: number }) => number) =>
    new client.Gauge({
      name,
      help,
      registers: [registry],
      async collect() {
        try {
          this.set(pick(await statfs(dataDir)));
        } catch {
          /* the directory is missing: /ready reports it */
        }
      },
    });
  disk("skjald_data_dir_free_bytes", "Bytes available to the service on the filesystem holding DATA_DIR (uploads wait here).", (s) => s.bavail * s.bsize);
  disk("skjald_data_dir_total_bytes", "Size of the filesystem holding DATA_DIR.", (s) => s.blocks * s.bsize);
}

export interface MetricsServerOptions {
  port: number;
  /** 127.0.0.1 unless the process runs in a container whose compose file publishes the port on host loopback. */
  host?: string;
  pool: Pool;
  dataDir: string;
  dailyCostLimitUsd: number;
}

/**
 * The metrics listener is a SEPARATE server from the public API, so the public port can never
 * serve /metrics regardless of what a proxy forwards. It is unauthenticated: the bind address is
 * the security boundary (same reasoning as Maskin's agent-server and SeaweedFS listeners).
 */
export function startMetricsServer(o: MetricsServerOptions): http.Server {
  registerScrapeTimeGauges(o.pool, o.dataDir, o.dailyCostLimitUsd);
  const server = http.createServer(async (req, res) => {
    if (req.method === "GET" && req.url?.split("?")[0] === "/metrics") {
      try {
        const body = await registry.metrics();
        res.writeHead(200, { "Content-Type": registry.contentType });
        res.end(body);
      } catch (e) {
        log("error", "metrics_scrape_failed", { error: (e as Error).message });
        res.writeHead(500).end();
      }
      return;
    }
    res.writeHead(404).end();
  });
  const host = o.host ?? "127.0.0.1";
  server.listen(o.port, host, () => log("info", "metrics_listening", { host, port: o.port }));
  return server;
}
