import { serve } from "@hono/node-server";
import { mkdir } from "node:fs/promises";
import { assertProductionSafe, loadConfig } from "./config.js";
import { createPool, migrate } from "./db.js";
import { createApp } from "./app.js";
import { Routes } from "./routes.js";
import { OpenRouter } from "./openrouter.js";
import { startWorker } from "./worker.js";
import { startMetricsServer } from "./metrics.js";
import { setDraining } from "./ready.js";
import { log } from "./log.js";
import { instanceIdOf } from "./instance.js";
import { createDanishEngine } from "./hviske.js";
import { startSyncMaintenance } from "./sync/maintenance.js";

const cfg = loadConfig();
{
  let providers: string[];
  try {
    providers = new Routes(cfg).providers();
  } catch (e) {
    // A bad TRANSCRIBE_ROUTES or a route key missing from the container: say so like the other check failures, not as a raw stack.
    log("error", "unsafe_production_config", { problem: `TRANSCRIBE_ROUTES: ${e instanceof Error ? e.message : String(e)}` });
    process.exit(1);
  }
  const safety = assertProductionSafe(cfg, providers);
  for (const w of safety.warnings) log("warn", "non_eu_processing", { note: w });
  if (safety.errors.length) {
    for (const e of safety.errors) log("error", "unsafe_production_config", { problem: e });
    process.exit(1);
  }
}
await mkdir(cfg.DATA_DIR, { recursive: true });
const pool = createPool(cfg.DATABASE_URL);
await migrate(pool);
const danish = createDanishEngine(cfg); // null unless HVISKE_CLOUD_ENABLED=1 (licence fence, hviske.ts)
const stopWorker = startWorker(pool, new OpenRouter(cfg), cfg, { danish });
const stopSyncMaintenance = cfg.SYNC_ENABLED === "1" ? startSyncMaintenance(pool, cfg) : () => {}; // compaction, freeze evaluation, erase
const server = serve({ fetch: createApp(pool, cfg).fetch, port: cfg.PORT });
log("info", "listening", { port: cfg.PORT, instance: instanceIdOf(cfg) });
if (!cfg.INSTANCE_ID) log("warn", "instance_id_random", { note: "INSTANCE_ID is unset: after a restart this process cannot requeue the jobs the previous one left running (they fail as instance_lost after ORPHAN_FAIL_AFTER_MINUTES). Set a stable INSTANCE_ID per replica." });

// Prometheus listener: separate from the public port. METRICS_HOST stays 127.0.0.1 unless the
// process runs in a container, where compose sets 0.0.0.0 and publishes it on the host's loopback only.
// METRICS_PORT=0 turns it off.
const metricsPort = Number(process.env.METRICS_PORT ?? 9464);
const metricsServer = metricsPort
  ? startMetricsServer({ port: metricsPort, host: process.env.METRICS_HOST, pool, dataDir: cfg.DATA_DIR, dailyCostLimitUsd: cfg.DAILY_COST_LIMIT_USD })
  : null;

// Graceful stop (SIGTERM from `docker stop` / Coolify redeploy): /ready goes 503, no new uploads are
// accepted, the job in flight gets SHUTDOWN_GRACE_SECONDS to finish, and if it does not it is put back
// in the queue. compose's stop_grace_period must be longer than this. A second signal exits at once.
const graceMs = Number(process.env.SHUTDOWN_GRACE_SECONDS ?? 100) * 1000;
let shuttingDown = false;
for (const sig of ["SIGINT", "SIGTERM"] as const) {
  process.on(sig, async () => {
    if (shuttingDown) process.exit(1);
    shuttingDown = true;
    log("info", "shutdown_started", { signal: sig, graceMs });
    setDraining();
    setTimeout(() => process.exit(1), graceMs + 15_000).unref();
    server.close();
    if ("closeIdleConnections" in server) server.closeIdleConnections(); // keep-alive sockets would hold close() open
    stopSyncMaintenance();
    await stopWorker(graceMs);
    await danish?.close();
    metricsServer?.close();
    await pool.end().catch(() => {});
    log("info", "shutdown_done");
    process.exit(0);
  });
}
