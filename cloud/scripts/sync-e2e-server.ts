/**
 * TEST HARNESS for scripts/test-sync-e2e.sh. Not part of the service and never deployed.
 *
 * Boots the real service (src/app.ts, SYNC_ENABLED=1, DEV_LOGIN=1) on an embedded Postgres exactly the way test/sync.test.ts
 * does, serves it on PORT, and opens a second listener on CTL_PORT (127.0.0.1 only) with the few things a test needs and a
 * client cannot do: move the service's clock, run the maintenance sweeps as if days had passed, read the stored rows, and run
 * SQL (to put a plan on an account, shrink a quota, count rows after an account deletion).
 *
 *   PORT=55501 CTL_PORT=55502 PGPORT=55503 npx tsx scripts/sync-e2e-server.ts
 *
 * Prints one line `READY {...}` when both listeners are up. SIGTERM stops everything and removes the database.
 */
import EmbeddedPostgres from "embedded-postgres";
import { createServer } from "node:http";
import { serve } from "@hono/node-server";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createApp } from "../src/app.js";
import { loadConfig } from "../src/config.js";
import { createPool, migrate } from "../src/db.js";
import { compactTombstones, evaluateFreezes, syncMaintenanceOnce } from "../src/sync/maintenance.js";

const PORT = Number(process.env.PORT ?? 55501);
const CTL_PORT = Number(process.env.CTL_PORT ?? 55502);
const PGPORT = Number(process.env.PGPORT ?? 55503);

const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-sync-e2e-"));
const pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: PGPORT, persistent: false });
await pg.initialise();
await pg.start();
await pg.createDatabase("t");
const env = {
  DATABASE_URL: `postgres://t:t@localhost:${PGPORT}/t`,
  OPENROUTER_API_KEY: "x",
  API_KEYS: "skjald:static-key",
  DATA_DIR: path.join(dir, "data"),
  SYNC_ENABLED: "1",
  DEV_LOGIN: "1",
  NODE_ENV: "development",
  DIARIZE_ENABLED: "0",
  // The runs are quick and sequential: never let the limiter be the thing under test.
  SYNC_PUSH_PER_MINUTE: process.env.SYNC_PUSH_PER_MINUTE ?? "100000",
  SYNC_PULL_PER_MINUTE: process.env.SYNC_PULL_PER_MINUTE ?? "100000",
};
const cfg = loadConfig(env);
const pool = createPool(cfg.DATABASE_URL);
await migrate(pool);

let offsetMs = 0;
const now = () => new Date(Date.now() + offsetMs);
const app = createApp(pool, cfg, { now, apple: null });
const api = serve({ fetch: app.fetch, port: PORT, hostname: "127.0.0.1" });

const send = (res: import("node:http").ServerResponse, status: number, body: unknown) => {
  res.writeHead(status, { "content-type": "application/json" });
  res.end(JSON.stringify(body));
};

const ctl = createServer(async (req, res) => {
  try {
    const url = new URL(req.url ?? "/", "http://x");
    let body: Record<string, unknown> = {};
    if (req.method === "POST") {
      const chunks: Buffer[] = [];
      for await (const c of req) chunks.push(c as Buffer);
      body = chunks.length ? JSON.parse(Buffer.concat(chunks).toString()) : {};
    }
    switch (url.pathname) {
      case "/ctl/clock": // the service's clock runs this many ms ahead of real time (negative: behind)
        offsetMs = Number(body.offsetMs ?? 0);
        return send(res, 200, { offsetMs });
      case "/ctl/subscribe": {
        const acc = await pool.query("SELECT id FROM accounts WHERE email = $1", [body.email]);
        if (!acc.rows[0]) return send(res, 404, { error: "no such account" });
        const days = Number(body.days ?? 30);
        await pool.query(
          `INSERT INTO subscriptions (account_id, original_transaction_id, product_id, tier_id, status, original_purchase_date, period_start, period_end, environment)
           VALUES ($1,$2,'x',$3,$4, now(), now(), $5, 'sandbox')`,
          [acc.rows[0].id, `tx-${Math.random()}`, body.tier ?? "personal", body.status ?? "active", new Date(Date.now() + days * 86400_000)],
        );
        return send(res, 200, { accountId: acc.rows[0].id });
      }
      case "/ctl/compact": // as if the tombstone window had passed
        return send(res, 200, { removed: await compactTombstones(pool, cfg, new Date(now().getTime() + (Number(body.days ?? 91)) * 86400_000)) });
      case "/ctl/maintenance": // one sweep (compaction, freezes, erase) as if `days` had passed
        await syncMaintenanceOnce(pool, cfg, new Date(now().getTime() + Number(body.days ?? 0) * 86400_000));
        return send(res, 200, { ok: true });
      case "/ctl/freezes":
        return send(res, 200, await evaluateFreezes(pool, cfg, new Date(now().getTime() + Number(body.days ?? 0) * 86400_000)));
      case "/ctl/dump": {
        const objects = await pool.query("SELECT account_id, object_id, kind, hlc, deleted, size, seq, encode(ciphertext, 'hex') AS ct FROM sync_objects ORDER BY seq");
        const state = await pool.query("SELECT account_id, next_seq, compacted_through_seq, object_count, bytes_stored, keyring FROM sync_state");
        const devices = await pool.query("SELECT id, account_id, name, platform, revoked_at FROM devices");
        return send(res, 200, { objects: objects.rows, state: state.rows, devices: devices.rows });
      }
      case "/ctl/sql": {
        const r = await pool.query(String(body.sql), (body.params as unknown[]) ?? []);
        return send(res, 200, { rows: r.rows, rowCount: r.rowCount });
      }
      case "/ctl/stop":
        send(res, 200, { ok: true });
        setTimeout(() => void shutdown(), 50);
        return;
      default:
        return send(res, 404, { error: "unknown control path" });
    }
  } catch (e) {
    return send(res, 500, { error: (e as Error).message });
  }
});
await new Promise<void>((resolve) => ctl.listen(CTL_PORT, "127.0.0.1", resolve));

async function shutdown() {
  api.close();
  ctl.close();
  await pool.end().catch(() => {});
  await pg.stop().catch(() => {});
  await rm(dir, { recursive: true, force: true }).catch(() => {});
  process.exit(0);
}
process.on("SIGTERM", () => void shutdown());
process.on("SIGINT", () => void shutdown());

console.log(`READY ${JSON.stringify({ port: PORT, ctl: CTL_PORT, pg: PGPORT })}`);
