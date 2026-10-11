import { z } from "zod";
import { createRoute } from "@hono/zod-openapi";
import type { Context } from "hono";
import type { App, Ctx, Env } from "../context.js";
import { failed, syncGate } from "../sync/guard.js";
import { eraseAccountData, parseCursor, pullChanges, pushChanges, KINDS } from "../sync/store.js";
import { registerSyncDeviceRoutes } from "./syncDevices.js";
import { log } from "../log.js";

/** The contract's API version for sync responses (cloud/docs/contract-v4-sync.md section 14). Other routes keep "3". */
export const SYNC_API_VERSION = "4";
export const v4 = (c: Context<Env>) => c.header("X-Skjald-Api", SYNC_API_VERSION);

const KeyringBody = z.object({
  keyringVersion: z.number().int().min(1),
  wrappedKeyBlobs: z.array(z.object({ keyId: z.string().min(1).max(64), wrapped: z.string().min(1).max(4096) })).min(1).max(16),
});
const EraseBody = z.object({ confirm: z.literal("delete synced copy") });

const doc = (method: "get" | "post" | "put" | "delete", path: string, summary: string, responses: Record<number, string>, body?: z.ZodType) =>
  createRoute({
    method,
    path,
    summary,
    tags: ["sync"],
    request: body ? { body: { content: { "application/json": { schema: body } } } } : undefined,
    responses: Object.fromEntries(Object.entries(responses).map(([k, v]) => [k, { description: v }])),
  });

const ChangeIn = z.object({ objectId: z.string(), kind: z.enum(KINDS), hlc: z.string(), deleted: z.boolean().optional(), ciphertext: z.string().optional() });
const err = (code: string) => `{error, code: "${code}"}`;

/**
 * Sync (contract-v4-sync.md). Mounted ONLY when SYNC_ENABLED=1 (app.ts): with it off none of these paths exist and answer 404.
 * The server stores opaque ciphertext and metadata; it never parses the blob beyond its version byte.
 */
export function registerSyncRoutes(app: App, ctx: Ctx): void {
  const { pool, cfg, now } = ctx;
  app.use("/v1/sync/*", async (c, next) => {
    await next();
    v4(c);
  });

  // OpenAPI entries (documentation only: validation is done by hand so errors keep the contract's {error, code} shape).
  const reg = app.openAPIRegistry;
  reg.registerPath(doc("get", "/v1/sync/changes", "Pull changes after a cursor", { 200: "changes, cursor, hasMore, snapshotRequired", 204: "Nothing newer (If-None-Match)", 402: err("no_plan|sync_frozen"), 403: err("account_required|device_revoked"), 410: err("sync_erased"), 429: err("rate_limited") }));
  reg.registerPath(doc("post", "/v1/sync/changes", "Push changes (idempotent by objectId + hlc)", { 200: "per-record results and cursor", 400: err("bad_request|device_required|too_many_records"), 402: err("no_plan|sync_frozen"), 409: err("snapshot_required"), 413: err("batch_too_large"), 429: err("rate_limited") }, z.object({ changes: z.array(ChangeIn).max(cfg.SYNC_MAX_PUSH_RECORDS) })));
  reg.registerPath(doc("get", "/v1/sync/status", "Counts, cursor, freeze dates", { 200: "objectCount, bytesStored, byteCeiling, oldestTombstoneAt, cursor, frozenUntil, deviceCount, syncHours" }));
  reg.registerPath(doc("get", "/v1/sync/export", "Every record as NDJSON (ciphertext), read-only, open while frozen", { 200: "application/x-ndjson" }));
  reg.registerPath(doc("post", "/v1/sync/enable", "Turn sync on again on this device after sync_erased", { 204: "Enabled" }));
  reg.registerPath(doc("delete", "/v1/sync/data", "Delete my synced copy", { 204: "Erased" }, EraseBody));
  reg.registerPath(doc("put", "/v1/sync/keyring", "Store the code-wrapped data key (opaque)", { 204: "Stored" }, KeyringBody));
  reg.registerPath(doc("get", "/v1/sync/keyring", "Read the code-wrapped data key", { 200: "keyring", 404: err("not_found") }));

  app.get("/v1/sync/changes", async (c) => {
    const g = await syncGate(c, ctx, "read", { key: "sync_pull", max: cfg.SYNC_PULL_PER_MINUTE });
    if (failed(g)) return g.res;
    const since = parseCursor(c.req.query("since"));
    if (!since) return c.json({ error: "since is a cursor returned by the service", code: "bad_request" }, 400);
    const limit = Math.min(500, Math.max(1, Number(c.req.query("limit") ?? 200) || 200));
    const inm = c.req.header("if-none-match")?.replace(/"/g, "");
    if (inm && /^\d+$/.test(inm) && g.standing.state && g.standing.state.nextSeq - 1 <= Number(inm)) return c.body(null, 204);
    const page = await pullChanges(pool, g.accountId, g.deviceId, since, limit);
    return c.json(page, 200);
  });

  app.post("/v1/sync/changes", async (c) => {
    const g = await syncGate(c, ctx, "write", { key: "sync_push", max: cfg.SYNC_PUSH_PER_MINUTE });
    if (failed(g)) return g.res;
    if (g.standing.mode !== "active") return c.json({ error: "Sync needs a Skjald Cloud plan", code: "no_plan" }, 402); // unreachable: the gate refused
    // base64 is 4/3 of the bytes, plus JSON: refuse a body that cannot fit before reading it.
    const len = Number(c.req.header("content-length"));
    const rawMax = Math.ceil((cfg.SYNC_MAX_PUSH_BYTES * 4) / 3) + 64 * 1024;
    if (Number.isFinite(len) && len > rawMax) return c.json({ error: "Too much in one push", code: "batch_too_large" }, 413);
    const text = await c.req.text();
    if (text.length > rawMax) return c.json({ error: "Too much in one push", code: "batch_too_large" }, 413);
    let body: unknown;
    try {
      body = JSON.parse(text);
    } catch {
      body = null;
    }
    const changes = (body as { changes?: unknown } | null)?.changes;
    if (!Array.isArray(changes)) return c.json({ error: "Send {changes: [...]}", code: "bad_request" }, 400);
    if (changes.length > cfg.SYNC_MAX_PUSH_RECORDS) return c.json({ error: `At most ${cfg.SYNC_MAX_PUSH_RECORDS} records per push`, code: "too_many_records" }, 400);
    let approx = 0;
    for (const ch of changes) if (ch && typeof ch === "object" && typeof (ch as { ciphertext?: unknown }).ciphertext === "string") approx += Math.floor(((ch as { ciphertext: string }).ciphertext.length * 3) / 4);
    if (approx > cfg.SYNC_MAX_PUSH_BYTES) return c.json({ error: "Too much in one push", code: "batch_too_large" }, 413);

    const out = await pushChanges(pool, cfg, g.accountId, g.deviceId, changes, g.standing.byteCeiling, now());
    if (out.snapshotRequired) return c.json({ error: "Pull a full snapshot (since=0), merge, then push again", code: "snapshot_required" }, 409);
    log("info", "sync_push", { records: changes.length, accepted: out.accepted });
    return c.json({ results: out.results, cursor: out.cursor }, 200);
  });

  app.get("/v1/sync/status", async (c) => {
    const g = await syncGate(c, ctx, "enable"); // visible whatever the plan: the Settings row must be able to show a frozen account
    if (failed(g)) return g.res;
    const st = g.standing.state;
    const [tomb, dev] = await Promise.all([
      pool.query("SELECT min(received_at) AS at FROM sync_objects WHERE account_id = $1 AND deleted", [g.accountId]),
      pool.query("SELECT count(*)::int AS n FROM devices WHERE account_id = $1 AND revoked_at IS NULL AND session_id IS NOT NULL", [g.accountId]),
    ]);
    return c.json({
      objectCount: st?.objectCount ?? 0,
      bytesStored: st?.bytesStored ?? 0,
      byteCeiling: g.standing.mode === "active" ? g.standing.byteCeiling : null,
      syncHours: g.standing.mode === "active" ? g.standing.syncHours : null, // the cap the app compares its own hours with (the contract's tier.syncHours)
      oldestTombstoneAt: tomb.rows[0]?.at ? new Date(tomb.rows[0].at).toISOString() : null,
      cursor: String((st?.nextSeq ?? 1) - 1),
      frozenUntil: g.standing.mode === "frozen" ? g.standing.frozenUntil.toISOString() : null,
      exportUntil: g.standing.mode === "frozen" ? g.standing.exportUntil.toISOString() : null,
      deviceCount: dev.rows[0].n,
    });
  });

  app.get("/v1/sync/export", async (c) => {
    const g = await syncGate(c, ctx, "export", { key: "sync_pull", max: cfg.SYNC_PULL_PER_MINUTE });
    if (failed(g)) return g.res;
    const accountId = g.accountId;
    const enc = new TextEncoder();
    const stream = new ReadableStream<Uint8Array>({
      async start(controller) {
        try {
          let since = { seq: 0, snapshot: false };
          for (;;) {
            const page = await pullChanges(pool, accountId, null, since, 200);
            for (const ch of page.changes) controller.enqueue(enc.encode(JSON.stringify(ch) + "\n"));
            if (!page.hasMore) break;
            since = parseCursor(page.cursor)!;
          }
          controller.close();
        } catch (e) {
          controller.error(e);
        }
      },
    });
    return new Response(stream, { status: 200, headers: { "content-type": "application/x-ndjson", "X-Skjald-Api": SYNC_API_VERSION } });
  });

  app.post("/v1/sync/enable", async (c) => {
    const g = await syncGate(c, ctx, "enable");
    if (failed(g)) return g.res;
    // After a deleted synced copy this device starts over: nothing older is owed to it, so the compaction watermark is not held against it.
    await pool.query(
      `UPDATE devices SET sync_enabled_at = $2,
         last_pull_cursor_seen = CASE WHEN (SELECT erased_at FROM sync_state WHERE account_id = $3) IS NULL THEN last_pull_cursor_seen
           ELSE GREATEST(last_pull_cursor_seen, (SELECT compacted_through_seq FROM sync_state WHERE account_id = $3)) END
       WHERE id = $1`,
      [g.deviceId, now(), g.accountId],
    );
    return c.body(null, 204);
  });

  app.delete("/v1/sync/data", async (c) => {
    const g = await syncGate(c, ctx, "erase");
    if (failed(g)) return g.res;
    const body = EraseBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: 'Send {confirm: "delete synced copy"}', code: "bad_request" }, 400);
    const n = await eraseAccountData(pool, g.accountId, now());
    // This device chose to erase: it stays enabled (its enable stamp moves past the erase), the others get 410 sync_erased.
    await pool.query(
      "UPDATE devices SET sync_enabled_at = $2, last_pull_cursor_seen = GREATEST(last_pull_cursor_seen, (SELECT compacted_through_seq FROM sync_state WHERE account_id = $3)) WHERE id = $1",
      [g.deviceId, new Date(now().getTime() + 1), g.accountId],
    );
    log("info", "sync_erased", { objects: n });
    return c.body(null, 204);
  });

  app.put("/v1/sync/keyring", async (c) => {
    const g = await syncGate(c, ctx, "write");
    if (failed(g)) return g.res;
    const body = KeyringBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {keyringVersion, wrappedKeyBlobs: [{keyId, wrapped}]}", code: "bad_request" }, 400);
    await pool.query("INSERT INTO sync_state (account_id, keyring) VALUES ($1,$2) ON CONFLICT (account_id) DO UPDATE SET keyring = $2", [g.accountId, JSON.stringify(body.data)]);
    return c.body(null, 204);
  });

  app.get("/v1/sync/keyring", async (c) => {
    const g = await syncGate(c, ctx, "read");
    if (failed(g)) return g.res;
    const r = await pool.query("SELECT keyring FROM sync_state WHERE account_id = $1", [g.accountId]);
    if (!r.rows[0]?.keyring) return c.json({ error: "No keyring", code: "not_found" }, 404);
    return c.json(r.rows[0].keyring, 200);
  });

  registerSyncDeviceRoutes(app, ctx);
}
