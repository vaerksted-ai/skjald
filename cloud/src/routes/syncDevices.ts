import { z } from "zod";
import { createRoute } from "@hono/zod-openapi";
import type { Context } from "hono";
import { hashToken } from "../auth.js";
import type { App, Ctx, Env } from "../context.js";
import { v4 } from "./sync.js";

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const RegisterBody = z.object({ name: z.string().trim().min(1).max(100), platform: z.enum(["ios", "ipados", "macos", "windows"]), appVersion: z.string().max(40).default("") });
const RenameBody = z.object({ name: z.string().trim().min(1).max(100) });

// eslint-disable-next-line @typescript-eslint/no-explicit-any
const view = (r: any, currentSession: string | null) => ({
  id: r.id as string,
  name: r.name as string,
  platform: r.platform as string,
  appVersion: r.app_version as string,
  createdAt: new Date(r.created_at).toISOString(),
  lastSeenAt: new Date(r.last_seen_at).toISOString(),
  current: !!currentSession && r.session_id === currentSession,
  syncEnabledAt: r.sync_enabled_at ? new Date(r.sync_enabled_at).toISOString() : null,
});

const COLS = "id, name, platform, app_version, created_at, last_seen_at, session_id, sync_enabled_at";

/** POST/GET /v1/devices, PATCH/DELETE /v1/devices/{id} (contract section 3). Registered after the existing PUT/DELETE /v1/devices/push. */
export function registerSyncDeviceRoutes(app: App, ctx: Ctx): void {
  const { pool, cfg, now } = ctx;
  const reg = app.openAPIRegistry;
  const d = (method: "get" | "post" | "patch" | "delete", path: string, summary: string, body?: z.ZodType) =>
    reg.registerPath(createRoute({ method, path, summary, tags: ["sync"], request: body ? { body: { content: { "application/json": { schema: body } } } } : undefined, responses: { 200: { description: "OK" } } }));
  d("post", "/v1/devices", "Register this device (idempotent per session)", RegisterBody);
  d("get", "/v1/devices", "List this account's devices");
  d("patch", "/v1/devices/{id}", "Rename a device", RenameBody);
  d("delete", "/v1/devices/{id}", "Revoke a device and its session");

  const account = (c: Context<Env>) => c.get("accountId") ?? null;
  const noAccount = (c: Context<Env>) => c.json({ error: "Devices need a signed-in account; a static API key has none", code: "account_required" }, 403);
  const currentSession = async (c: Context<Env>): Promise<string | null> => {
    const token = c.req.header("authorization")?.replace(/^Bearer\s+/i, "").trim() ?? "";
    return ((await pool.query("SELECT id FROM sessions WHERE token_hash = $1", [hashToken(token)])).rows[0]?.id as string | undefined) ?? null;
  };

  app.post("/v1/devices", async (c) => {
    v4(c);
    const accountId = account(c);
    if (!accountId) return noAccount(c);
    const body = RegisterBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: 'Send {name, platform: "ios"|"ipados"|"macos"|"windows", appVersion}', code: "bad_request" }, 400);
    const session = await currentSession(c);
    if (!session) return c.json({ error: "Unauthorized" }, 401);
    const existing = await pool.query(`SELECT ${COLS} FROM devices WHERE session_id = $1 AND revoked_at IS NULL`, [session]);
    if (existing.rows[0]) {
      await pool.query("UPDATE devices SET app_version = $2, last_seen_at = $3 WHERE id = $1", [existing.rows[0].id, body.data.appVersion || existing.rows[0].app_version, now()]);
      return c.json({ device: view({ ...existing.rows[0], app_version: body.data.appVersion || existing.rows[0].app_version }, session) }, 200);
    }
    const active = await pool.query("SELECT count(*)::int AS n FROM devices WHERE account_id = $1 AND revoked_at IS NULL AND session_id IS NOT NULL", [accountId]);
    if (active.rows[0].n >= cfg.SYNC_MAX_DEVICES) return c.json({ error: "Too many devices. Remove one first.", code: "device_limit" }, 429);
    const t = now();
    const ins = await pool.query(
      `INSERT INTO devices (account_id, name, platform, app_version, session_id, created_at, last_seen_at) VALUES ($1,$2,$3,$4,$5,$6,$6) RETURNING ${COLS}`,
      [accountId, body.data.name, body.data.platform, body.data.appVersion, session, t],
    );
    return c.json({ device: view(ins.rows[0], session) }, 201);
  });

  app.get("/v1/devices", async (c) => {
    v4(c);
    const accountId = account(c);
    if (!accountId) return noAccount(c);
    const session = await currentSession(c);
    const { rows } = await pool.query(`SELECT ${COLS} FROM devices WHERE account_id = $1 AND revoked_at IS NULL AND session_id IS NOT NULL ORDER BY created_at`, [accountId]);
    return c.json({ devices: rows.map((r) => view(r, session)) });
  });

  app.patch("/v1/devices/:id", async (c) => {
    v4(c);
    const accountId = account(c);
    if (!accountId) return noAccount(c);
    const id = c.req.param("id");
    if (!UUID.test(id)) return c.json({ error: "No such device", code: "not_found" }, 404);
    const body = RenameBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {name}", code: "bad_request" }, 400);
    const r = await pool.query(`UPDATE devices SET name = $3 WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL RETURNING ${COLS}`, [id, accountId, body.data.name]);
    if (!r.rows[0]) return c.json({ error: "No such device", code: "not_found" }, 404);
    return c.json({ device: view(r.rows[0], await currentSession(c)) });
  });

  app.delete("/v1/devices/:id", async (c) => {
    v4(c);
    const accountId = account(c);
    if (!accountId) return noAccount(c);
    const id = c.req.param("id");
    if (!UUID.test(id)) return c.json({ error: "No such device", code: "not_found" }, 404);
    // Revokes the device and its session; synced objects stay. Deleting the session NULLs devices.session_id (ON DELETE SET NULL).
    const dev = await pool.query("UPDATE devices SET revoked_at = $3 WHERE id = $1 AND account_id = $2 AND revoked_at IS NULL RETURNING session_id", [id, accountId, now()]);
    if (!dev.rows[0]) return c.json({ error: "No such device", code: "not_found" }, 404);
    if (dev.rows[0].session_id) await pool.query("DELETE FROM sessions WHERE id = $1 AND account_id = $2", [dev.rows[0].session_id, accountId]);
    return c.body(null, 204);
  });
}
