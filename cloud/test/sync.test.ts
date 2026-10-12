import { afterAll, beforeAll, describe, expect, it } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createApp } from "../src/app.js";
import { createSession } from "../src/accounts.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { deleteAccount } from "../src/accounts.js";
import { compactTombstones, evaluateFreezes, syncMaintenanceOnce } from "../src/sync/maintenance.js";

const PORT = 54431;
let pg: EmbeddedPostgres, pool: Pool, cfg: Config, dir: string;
let offsetMs = 0;
const now = () => new Date(Date.now() + offsetMs);
let app: ReturnType<typeof createApp>;
let offApp: ReturnType<typeof createApp>;

beforeAll(async () => {
  dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-sync-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: PORT, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  const env = { DATABASE_URL: `postgres://t:t@localhost:${PORT}/t`, OPENROUTER_API_KEY: "x", API_KEYS: "skjald:static-key", DATA_DIR: path.join(dir, "data") };
  cfg = loadConfig({ ...env, SYNC_ENABLED: "1" });
  pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
  app = createApp(pool, cfg, { now, apple: null });
  offApp = createApp(pool, loadConfig(env), { now, apple: null }); // SYNC_ENABLED unset
}, 120_000);
afterAll(async () => {
  await pool?.end();
  await pg?.stop();
});

let n = 0;
interface Client { accountId: string; token: string; deviceId: string }
async function account(plan: "personal" | "business" | null = "personal"): Promise<string> {
  const a = await pool.query("INSERT INTO accounts (email) VALUES ($1) RETURNING id", [`u${++n}@example.com`]);
  const id = a.rows[0].id as string;
  if (plan) await subscribe(id, plan);
  return id;
}
const subscribe = (id: string, tier: string, status = "active", periodEnd = new Date(Date.now() + 30 * 86400_000)) =>
  pool.query(
    `INSERT INTO subscriptions (account_id, original_transaction_id, product_id, tier_id, status, original_purchase_date, period_start, period_end, environment)
     VALUES ($1,$2,'x',$3,$4, now(), now(), $5, 'sandbox')`,
    [id, `tx-${++n}`, tier, status, periodEnd],
  );
const call = (a: ReturnType<typeof createApp>, method: string, url: string, token: string | null, body?: unknown, headers: Record<string, string> = {}) =>
  a.request(url, { method, headers: { ...(token ? { authorization: `Bearer ${token}` } : {}), ...(body !== undefined ? { "content-type": "application/json" } : {}), ...headers }, body: body !== undefined ? JSON.stringify(body) : undefined });
async function client(accountId: string, name = "Test iPhone"): Promise<Client> {
  const token = await createSession(pool, cfg, accountId, { platform: "ios", appVersion: "1.0", deviceName: name }, now());
  const r = await call(app, "POST", "/v1/devices", token, { name, platform: "ios", appVersion: "1.0" });
  expect(r.status).toBe(201);
  return { accountId, token, deviceId: ((await r.json()) as { device: { id: string } }).device.id };
}
const ct = (text: string, version = 1) => Buffer.concat([Buffer.from([version]), Buffer.from(text)]).toString("base64");
const hlc = (wall: number, counter = 0, dev = "abcdef01") => `${String(wall).padStart(13, "0")}-${String(counter).padStart(5, "0")}-${dev}`;
const W = 1_700_000_000_000;
const rec = (objectId: string, h: string, text = "x", extra: Record<string, unknown> = {}) => ({ objectId, kind: "outcome", hlc: h, deleted: false, ciphertext: ct(text), ...extra });
const tomb = (objectId: string, h: string) => ({ objectId, kind: "meeting", hlc: h, deleted: true });
const dev = (c: Client) => ({ "x-skjald-device": c.deviceId });
const push = (c: Client, changes: unknown[]) => call(app, "POST", "/v1/sync/changes", c.token, { changes }, dev(c));
const pull = (c: Client, since = "0", q = "") => call(app, "GET", `/v1/sync/changes?since=${since}${q}`, c.token, undefined, dev(c));
type Pull = { changes: Array<{ objectId: string; seq: number; deleted: boolean; ciphertext: string }>; cursor: string; hasMore: boolean; snapshotRequired: boolean };
type Push = { results: Array<{ objectId: string; status: string; code: string | null; seq: number | null; storedHlc: string | null }>; cursor: string };

describe("SYNC_ENABLED off", () => {
  it("mounts nothing: sync and the new device routes are 404, and the existing push route still works", async () => {
    const id = await account();
    const token = await createSession(pool, cfg, id, { platform: "ios", appVersion: "1.0" }, now());
    for (const [m, u] of [["GET", "/v1/sync/changes"], ["POST", "/v1/sync/changes"], ["GET", "/v1/sync/status"], ["GET", "/v1/sync/export"], ["DELETE", "/v1/sync/data"], ["GET", "/v1/devices"], ["POST", "/v1/devices"]] as const) {
      expect((await call(offApp, m, u, token, m === "GET" ? undefined : {})).status).toBe(404);
    }
    const t = "ab".repeat(32);
    expect((await call(offApp, "PUT", "/v1/devices/push", token, { platform: "ios", token: t, environment: "development" })).status).toBe(204);
    expect((await call(offApp, "GET", "/v1/me", token)).status).toBe(200);
    const doc = (await (await offApp.request("/openapi.json")).json()) as { paths: Record<string, unknown> };
    expect(Object.keys(doc.paths).some((p) => p.startsWith("/v1/sync"))).toBe(false);
    expect((await offApp.request("/health")).headers.get("X-Skjald-Api")).toBe("3");
  });
  it("defaults to off", () => expect(loadConfig({ DATABASE_URL: "x", OPENROUTER_API_KEY: "x", API_KEYS: "a:b" }).SYNC_ENABLED).toBe("0"));
});

describe("auth and devices", () => {
  it("is account sessions only, needs a registered device, and cuts off a revoked one", async () => {
    const id = await account();
    const c = await client(id);
    expect((await call(app, "GET", "/v1/sync/changes", "static-key", undefined, dev(c))).status).toBe(403);
    const noDev = await call(app, "GET", "/v1/sync/changes", c.token);
    expect(noDev.status).toBe(400);
    expect(((await noDev.json()) as { code: string }).code).toBe("device_required");
    expect((await pull(c)).status).toBe(200);
    expect((await pull(c)).headers.get("X-Skjald-Api")).toBe("4");

    // Another account's device id is device_revoked, not a leak.
    const other = await client(await account());
    const r = await call(app, "GET", "/v1/sync/changes", c.token, undefined, dev(other));
    expect(r.status).toBe(403);
    expect(((await r.json()) as { code: string }).code).toBe("device_revoked");

    // A second device revokes the first: its session dies with it.
    const c2 = Object.assign(await client(id, "Second"), {});
    expect((await call(app, "DELETE", `/v1/devices/${c.deviceId}`, c2.token)).status).toBe(204);
    const gone = await pull(c);
    expect(gone.status).toBe(401); // the session is gone
    const stale = await call(app, "GET", "/v1/sync/changes", c2.token, undefined, dev(c));
    expect(stale.status).toBe(403);
    expect(((await stale.json()) as { code: string }).code).toBe("device_revoked");
    expect((await call(app, "DELETE", `/v1/devices/${c.deviceId}`, c2.token)).status).toBe(404);
  });

  it("registers idempotently per session, lists, renames, and limits active devices", async () => {
    const id = await account();
    const c = await client(id, "Sebastian's iPhone");
    const again = await call(app, "POST", "/v1/devices", c.token, { name: "other", platform: "ios", appVersion: "1.1" });
    expect(again.status).toBe(200);
    expect(((await again.json()) as { device: { id: string } }).device.id).toBe(c.deviceId);
    const ren = await call(app, "PATCH", `/v1/devices/${c.deviceId}`, c.token, { name: "Work phone" });
    expect(((await ren.json()) as { device: { name: string } }).device.name).toBe("Work phone");
    const list = (await (await call(app, "GET", "/v1/devices", c.token)).json()) as { devices: Array<{ id: string; current: boolean; name: string }> };
    expect(list.devices).toHaveLength(1);
    expect(list.devices[0]).toMatchObject({ id: c.deviceId, current: true, name: "Work phone" });
    expect((await call(app, "POST", "/v1/devices", c.token, { name: "x", platform: "android" })).status).toBe(400);
    for (let i = 1; i < cfg.SYNC_MAX_DEVICES; i++) await client(id, `d${i}`);
    const t = await createSession(pool, cfg, id, { platform: "ios", appVersion: "1" }, now());
    const over = await call(app, "POST", "/v1/devices", t, { name: "11th", platform: "ios" });
    expect(over.status).toBe(429);
    expect(((await over.json()) as { code: string }).code).toBe("device_limit");
  });

  it("sign-out revokes the device (existing logout route, unchanged)", async () => {
    const c = await client(await account());
    expect((await call(app, "POST", "/v1/auth/logout", c.token)).status).toBe(204);
    const row = (await pool.query("SELECT session_id FROM devices WHERE id = $1", [c.deviceId])).rows[0];
    expect(row.session_id).toBeNull();
    await syncMaintenanceOnce(pool, cfg, now());
    expect((await pool.query("SELECT revoked_at FROM devices WHERE id = $1", [c.deviceId])).rows[0].revoked_at).not.toBeNull();
  });
});

describe("push and pull", () => {
  it("is idempotent by (object, hlc): a retry is a duplicate with the same seq", async () => {
    const c = await client(await account());
    const first = (await (await push(c, [rec("meeting-1", hlc(W))])).json()) as Push;
    expect(first.results[0]).toMatchObject({ status: "accepted", seq: 1 });
    const retry = (await (await push(c, [rec("meeting-1", hlc(W))])).json()) as Push;
    expect(retry.results[0]).toMatchObject({ status: "duplicate", seq: 1 });
    expect(((await (await pull(c)).json()) as Pull).changes).toHaveLength(1);
  });

  it("replaces older, answers superseded for newer-stored, and orders pulls by seq with one entry per object", async () => {
    const c = await client(await account());
    await push(c, [rec("a", hlc(W, 0), "one"), rec("b", hlc(W, 1), "two")]);
    await push(c, [rec("a", hlc(W + 5), "three")]);
    const sup = (await (await push(c, [rec("b", hlc(W - 1), "old")])).json()) as Push;
    expect(sup.results[0]).toMatchObject({ status: "superseded", storedHlc: hlc(W, 1) });
    const p = (await (await pull(c)).json()) as Pull;
    expect(p.changes.map((x) => x.objectId)).toEqual(["b", "a"]);
    expect(p.changes.map((x) => x.seq)).toEqual([2, 3]);
    expect(Buffer.from(p.changes[1]!.ciphertext, "base64").subarray(1).toString()).toBe("three");
    expect(p.cursor).toBe("3");
    expect(p.hasMore).toBe(false);
    expect(((await (await pull(c, "3")).json()) as Pull).changes).toEqual([]);
    expect((await call(app, "GET", "/v1/sync/changes?since=3", c.token, undefined, { ...dev(c), "if-none-match": "3" })).status).toBe(204);
    expect((await pull(c, "garbage")).status).toBe(400);
  });

  it("paginates by cursor and limit, and the same changes reach a second device", async () => {
    const id = await account();
    const c = await client(id);
    const d = await client(id, "iPad");
    await push(c, Array.from({ length: 5 }, (_, i) => rec(`o${i}`, hlc(W, i))));
    const p1 = (await (await pull(d, "0", "&limit=2")).json()) as Pull;
    expect(p1.changes).toHaveLength(2);
    expect(p1.hasMore).toBe(true);
    const p2 = (await (await pull(d, p1.cursor, "&limit=2")).json()) as Pull;
    expect(p2.changes.map((x) => x.objectId)).toEqual(["o2", "o3"]);
    const p3 = (await (await pull(d, p2.cursor, "&limit=2")).json()) as Pull;
    expect(p3.changes.map((x) => x.objectId)).toEqual(["o4"]);
    expect(p3.hasMore).toBe(false);
    expect(p3.cursor).toBe("5");
    // Another account never sees them.
    const e = await client(await account());
    expect(((await (await pull(e)).json()) as Pull).changes).toEqual([]);
  });

  it("rejects per record without failing the batch", async () => {
    const c = await client(await account());
    const big = Buffer.concat([Buffer.from([1]), Buffer.alloc(cfg.SYNC_MAX_RECORD_BYTES)]).toString("base64");
    const r = (await (await push(c, [
      rec("ok", hlc(W)),
      rec("bad id!", hlc(W)),
      { ...rec("k", hlc(W)), kind: "audio" },
      rec("future", hlc(Date.now() + 25 * 3600_000)),
      rec("v0", hlc(W), "x", { ciphertext: ct("x", 0) }),
      rec("empty", hlc(W), "x", { ciphertext: "" }),
      rec("huge", hlc(W), "x", { ciphertext: big }),
      rec("nohlc", "nope"),
    ])).json()) as Push;
    expect(r.results.map((x) => x.code ?? x.status)).toEqual(["accepted", "bad_object_id", "bad_kind", "clock_ahead", "bad_ciphertext_version", "bad_ciphertext_version", "too_large", "bad_request"]);
    // Behind is fine, and 23 h ahead is within the skew.
    const ok = (await (await push(c, [rec("old", hlc(1_000_000_000_000)), rec("soon", hlc(Date.now() + 23 * 3600_000))])).json()) as Push;
    expect(ok.results.map((x) => x.status)).toEqual(["accepted", "accepted"]);
  });

  it("enforces batch limits", async () => {
    const c = await client(await account());
    const many = await push(c, Array.from({ length: cfg.SYNC_MAX_PUSH_RECORDS + 1 }, (_, i) => rec(`m${i}`, hlc(W, i))));
    expect(many.status).toBe(400);
    expect(((await many.json()) as { code: string }).code).toBe("too_many_records");
    const chunk = Buffer.concat([Buffer.from([1]), Buffer.alloc(1_900_000)]).toString("base64");
    const heavy = await push(c, Array.from({ length: 5 }, (_, i) => rec(`h${i}`, hlc(W, i), "x", { ciphertext: chunk })));
    expect(heavy.status).toBe(413);
    expect(((await heavy.json()) as { code: string }).code).toBe("batch_too_large");
    expect((await call(app, "POST", "/v1/sync/changes", c.token, { nope: 1 }, dev(c))).status).toBe(400);
  });

  it("never stores anything but opaque bytes: the server does not parse the blob", async () => {
    const c = await client(await account());
    const junk = Buffer.concat([Buffer.from([1]), Buffer.from([0xff, 0xfe, 0x00, 0x7b])]).toString("base64");
    await push(c, [rec("j", hlc(W), "x", { ciphertext: junk })]);
    expect(((await (await pull(c)).json()) as Pull).changes[0]!.ciphertext).toBe(junk);
  });

  it("rate limits pushes and pulls per account with Retry-After", async () => {
    const c = await client(await account());
    const old = cfg.SYNC_PUSH_PER_MINUTE;
    cfg.SYNC_PUSH_PER_MINUTE = 2;
    try {
      expect((await push(c, [])).status).toBe(200);
      expect((await push(c, [])).status).toBe(200);
      const r = await push(c, []);
      expect(r.status).toBe(429);
      expect(r.headers.get("Retry-After")).toBeTruthy();
      expect(await r.json()).toMatchObject({ code: "rate_limited" });
    } finally {
      cfg.SYNC_PUSH_PER_MINUTE = old;
    }
  });
});

describe("tombstones, compaction and snapshots", () => {
  it("a tombstone replaces the object, an older edit cannot undo it, a newer edit restores it", async () => {
    const c = await client(await account());
    await push(c, [rec("meeting-1", hlc(W, 0), "title")]);
    await push(c, [tomb("meeting-1", hlc(W + 10))]);
    let p = (await (await pull(c)).json()) as Pull;
    expect(p.changes).toHaveLength(1);
    expect(p.changes[0]).toMatchObject({ deleted: true, ciphertext: "" });
    const older = (await (await push(c, [rec("meeting-1", hlc(W + 5), "edit")])).json()) as Push;
    expect(older.results[0]!.status).toBe("superseded");
    const newer = (await (await push(c, [rec("meeting-1", hlc(W + 20), "edit")])).json()) as Push;
    expect(newer.results[0]!.status).toBe("accepted");
    p = (await (await pull(c)).json()) as Pull;
    expect(p.changes[0]!.deleted).toBe(false);
  });

  it("compacts tombstones after 90 days and tells stale cursors and stale pushers to take a snapshot", async () => {
    const id = await account();
    const c = await client(id);
    const stale = await client(id, "Stale");
    await push(c, [rec("keep", hlc(W)), rec("gone", hlc(W)), tomb("gone", hlc(W + 1))]);
    await push(c, [rec("later", hlc(W))]); // seq 3
    // stale has seen up to seq 1 only (a pull of the first page).
    await pull(stale, "0", "&limit=1");
    const before = (await (await pull(c)).json()) as Pull;
    expect(before.changes.map((x) => x.objectId).sort()).toEqual(["gone", "keep", "later"]);

    expect(await compactTombstones(pool, cfg, now())).toBe(0); // not old enough
    offsetMs = 91 * 86400_000;
    try {
      expect(await compactTombstones(pool, cfg, now())).toBe(1);
    } finally {
      offsetMs = 0;
    }
    const st = (await pool.query("SELECT compacted_through_seq, object_count FROM sync_state WHERE account_id = $1", [id])).rows[0];
    expect(Number(st.compacted_through_seq)).toBe(3);
    expect(st.object_count).toBe(2);

    // A cursor below the watermark: no changes, snapshotRequired.
    const behind = (await (await pull(stale, "1")).json()) as Pull;
    expect(behind).toMatchObject({ snapshotRequired: true, changes: [] });
    // A push from a device that has not caught up: 409 for the whole request.
    const blocked = await push(stale, [rec("zombie", hlc(W))]);
    expect(blocked.status).toBe(409);
    expect(((await blocked.json()) as { code: string }).code).toBe("snapshot_required");
    // A caught-up device is fine.
    expect((await push(c, [rec("new", hlc(W))])).status).toBe(200);

    // The snapshot: from 0, paged with an s-cursor, then it may push.
    const s1 = (await (await pull(stale, "0", "&limit=1")).json()) as Pull;
    expect(s1.snapshotRequired).toBe(false);
    expect(s1.cursor.startsWith("s")).toBe(true);
    const s2 = (await (await pull(stale, s1.cursor, "&limit=1")).json()) as Pull;
    expect(s2.snapshotRequired).toBe(false);
    const s3 = (await (await pull(stale, s2.cursor, "&limit=5")).json()) as Pull;
    expect(s3.hasMore).toBe(false);
    expect(s3.cursor).toMatch(/^\d+$/);
    expect((await push(stale, [rec("zombie2", hlc(W))])).status).toBe(200);
  });
});

describe("quotas", () => {
  it("refuses a record past the byte ceiling and past the object cap, per record, and lets deletes through", async () => {
    const id = await account("personal");
    const c = await client(id);
    await pool.query("UPDATE sync_plans SET byte_ceiling = 1000 WHERE tier_id = 'personal'");
    try {
      const r = (await (await push(c, [rec("a", hlc(W), "x".repeat(400)), rec("b", hlc(W), "y".repeat(400)), rec("c", hlc(W), "z".repeat(400))])).json()) as Push;
      expect(r.results.map((x) => x.code ?? x.status)).toEqual(["accepted", "accepted", "quota_bytes"]);
      // Shrinking an object is allowed; a tombstone frees its bytes.
      expect(((await (await push(c, [tomb("a", hlc(W, 1))])).json()) as Push).results[0]!.status).toBe("accepted");
      expect(((await (await push(c, [rec("c", hlc(W), "z".repeat(400))])).json()) as Push).results[0]!.status).toBe("accepted");
    } finally {
      await pool.query("UPDATE sync_plans SET byte_ceiling = 314572800 WHERE tier_id = 'personal'");
    }
    const old = cfg.SYNC_MAX_OBJECTS;
    cfg.SYNC_MAX_OBJECTS = 3;
    try {
      const r = (await (await push(c, [rec("d", hlc(W)), rec("a", hlc(W, 9)) /* existing: no new object */])).json()) as Push;
      expect(r.results.map((x) => x.code ?? x.status)).toEqual(["quota_objects", "accepted"]);
    } finally {
      cfg.SYNC_MAX_OBJECTS = old;
    }
    const status = (await (await call(app, "GET", "/v1/sync/status", c.token, undefined, dev(c))).json()) as Record<string, unknown>;
    expect(status).toMatchObject({ objectCount: 3, syncHours: 200, deviceCount: 1 });
    expect(Number(status.bytesStored)).toBeGreaterThan(0);
  });

  it("uses the tier: business gets its own hours and ceiling; no plan means 402 no_plan", async () => {
    const biz = await client(await account("business"));
    const s = (await (await call(app, "GET", "/v1/sync/status", biz.token, undefined, dev(biz))).json()) as { syncHours: number; byteCeiling: number };
    expect(s).toMatchObject({ syncHours: 1000, byteCeiling: 1610612736 });
    const none = await client(await account(null));
    for (const r of [await push(none, [rec("a", hlc(W))]), await pull(none)]) {
      expect(r.status).toBe(402);
      expect(((await r.json()) as { code: string }).code).toBe("no_plan");
    }
    // A tier without a sync plan (the legacy 'pro') does not sync either.
    const pro = await client(await account("pro"));
    expect((await push(pro, [rec("a", hlc(W))])).status).toBe(402);
  });
});

describe("plan lapse", () => {
  it("freezes: writes 402 sync_frozen, reads and export still work, nothing deleted; resumes when the plan returns", async () => {
    const id = await account(null);
    await subscribe(id, "personal", "active", new Date(Date.now() + 86400_000));
    const c = await client(id);
    await push(c, [rec("a", hlc(W)), rec("b", hlc(W))]);
    await pool.query("UPDATE subscriptions SET status = 'expired', period_end = now() - interval '1 day' WHERE account_id = $1", [id]);

    const w = await push(c, [rec("c", hlc(W))]);
    expect(w.status).toBe(402);
    const body = (await w.json()) as { code: string; frozenUntil: string; exportUntil: string };
    expect(body.code).toBe("sync_frozen");
    expect(new Date(body.exportUntil).getTime() - new Date(body.frozenUntil).getTime()).toBe(30 * 86400_000);
    expect((await call(app, "PUT", "/v1/sync/keyring", c.token, { keyringVersion: 1, wrappedKeyBlobs: [{ keyId: "k", wrapped: "AA==" }] }, dev(c))).status).toBe(402);

    expect(((await (await pull(c)).json()) as Pull).changes).toHaveLength(2);
    const exp = await call(app, "GET", "/v1/sync/export", c.token, undefined, dev(c));
    expect(exp.status).toBe(200);
    const lines = (await exp.text()).trim().split("\n").map((l) => JSON.parse(l) as { objectId: string });
    expect(lines.map((l) => l.objectId).sort()).toEqual(["a", "b"]);
    const st = (await (await call(app, "GET", "/v1/sync/status", c.token, undefined, dev(c))).json()) as { frozenUntil: string; objectCount: number };
    expect(st.frozenUntil).toBe(body.frozenUntil);
    expect(st.objectCount).toBe(2);

    // The plan returns inside the window: sync resumes from the cursors.
    await subscribe(id, "personal");
    expect((await push(c, [rec("c", hlc(W))])).status).toBe(200);
    expect((await pool.query("SELECT frozen_at FROM sync_state WHERE account_id = $1", [id])).rows[0].frozen_at).toBeNull();
  });

  it("after 90 days only export works; after the export window the job erases the data and keeps the account", async () => {
    const id = await account(null);
    await subscribe(id, "personal", "active", new Date(Date.now() + 86400_000));
    cfg.SESSION_DAYS = 400; // the clock jumps 121 days: the session must outlive it
    const c = await client(id);
    await push(c, [rec("a", hlc(W))]);
    await pool.query("UPDATE subscriptions SET status = 'expired', period_end = now() - interval '1 hour' WHERE account_id = $1", [id]);
    await pull(c); // stamps the freeze
    await pool.query("UPDATE sessions SET expires_at = now() + interval '400 days' WHERE account_id = $1", [id]);
    try {
      offsetMs = 91 * 86400_000;
      expect((await pull(c)).status).toBe(402);
      expect((await call(app, "GET", "/v1/sync/export", c.token, undefined, dev(c))).status).toBe(200);
      // a daily job before exportUntil leaves the data
      expect((await evaluateFreezes(pool, cfg, now())).erased).toBe(0);
      offsetMs = 121 * 86400_000;
      expect((await call(app, "GET", "/v1/sync/export", c.token, undefined, dev(c))).status).toBe(402);
      expect((await evaluateFreezes(pool, cfg, now())).erased).toBe(1);
    } finally {
      offsetMs = 0;
      cfg.SESSION_DAYS = 90;
    }
    expect((await pool.query("SELECT count(*)::int AS n FROM sync_objects WHERE account_id = $1", [id])).rows[0].n).toBe(0);
    expect((await pool.query("SELECT erased_at FROM sync_state WHERE account_id = $1", [id])).rows[0].erased_at).not.toBeNull();
    expect((await pool.query("SELECT 1 FROM accounts WHERE id = $1", [id])).rowCount).toBe(1);
  });
});

describe("deletion", () => {
  it("DELETE /v1/sync/data needs the phrase, erases everything incl. tombstones and keyring, and other devices get 410", async () => {
    const id = await account();
    const a = await client(id);
    const b = await client(id, "iPad");
    await pull(b);
    await call(app, "PUT", "/v1/sync/keyring", a.token, { keyringVersion: 1, wrappedKeyBlobs: [{ keyId: "k1", wrapped: "AAAA" }] }, dev(a));
    expect((await call(app, "GET", "/v1/sync/keyring", b.token, undefined, dev(b))).status).toBe(200);
    await push(a, [rec("x", hlc(W)), rec("y", hlc(W)), tomb("y", hlc(W + 1))]);
    expect((await call(app, "DELETE", "/v1/sync/data", a.token, { confirm: "yes" }, dev(a))).status).toBe(400);
    expect((await call(app, "DELETE", "/v1/sync/data", a.token, { confirm: "delete synced copy" }, dev(a))).status).toBe(204);
    expect((await pool.query("SELECT count(*)::int AS n FROM sync_objects WHERE account_id = $1", [id])).rows[0].n).toBe(0);
    const gone = await pull(b);
    expect(gone.status).toBe(410);
    expect(((await gone.json()) as { code: string }).code).toBe("sync_erased");
    expect((await call(app, "GET", "/v1/sync/keyring", a.token, undefined, dev(a))).status).toBe(404);
    // The erasing device can start over; the other one can opt back in.
    expect((await push(a, [rec("fresh", hlc(W))])).status).toBe(200);
    expect((await call(app, "POST", "/v1/sync/enable", b.token, undefined, dev(b))).status).toBe(204);
    expect(((await (await pull(b)).json()) as Pull).changes.map((x) => x.objectId)).toEqual(["fresh"]);
  });

  it("deleting the account erases devices, sync objects and state in the same deletion", async () => {
    const id = await account();
    const c = await client(id);
    await push(c, [rec("x", hlc(W))]);
    const count = async (t: string) => Number((await pool.query(`SELECT count(*) AS n FROM ${t} WHERE account_id = $1`, [id])).rows[0].n);
    expect([await count("sync_objects"), await count("devices"), await count("sync_state")]).toEqual([1, 1, 1]);
    expect((await call(app, "DELETE", "/v1/accounts/me", c.token)).status).toBe(204);
    expect([await count("sync_objects"), await count("devices"), await count("sync_state")]).toEqual([0, 0, 0]);
    const id2 = await account();
    await client(id2);
    await deleteAccount(pool, cfg, id2);
    expect((await pool.query("SELECT count(*)::int AS n FROM devices WHERE account_id = $1", [id2])).rows[0].n).toBe(0);
  });
});

describe("additive", () => {
  it("adds only tables: no existing table gained a column", async () => {
    const cols = await pool.query("SELECT column_name FROM information_schema.columns WHERE table_name = 'tiers' AND table_schema = current_schema() ORDER BY 1");
    expect(cols.rows.map((r) => r.column_name)).toEqual(["active", "id", "name", "rank", "words_per_period"]);
    const pt = await pool.query("SELECT column_name FROM information_schema.columns WHERE table_name = 'push_tokens' AND table_schema = current_schema()");
    expect(pt.rows.map((r) => r.column_name)).not.toContain("device_id");
  });
});

describe("the object ids and kinds the sync engine sends", () => {
  it("accepts the contract's own ids (<meetingId>/<kind>/<subkey>) and the engine's four added kinds", async () => {
    const c = await client(await account());
    const m = "meeting-0b9d5e1c-1111-4222-8333-444455556666";
    const r = (await (await push(c, [
      { ...rec(`${m}/typed/n1`, hlc(W)), kind: "typed" },
      { ...rec(`${m}/quote/q1`, hlc(W)), kind: "quotes" },
      { ...rec(`${m}/markers`, hlc(W)), kind: "markers" },
      { ...rec(`${m}/gaps`, hlc(W)), kind: "gaps" },
      { ...rec(`${m}/edits/transcript-0b9d5e1c-1111-4222-8333-444455556666`, hlc(W)), kind: "edits" },
      { ...rec("tag-0b9d5e1c111142228333444455556666", hlc(W)), kind: "tag" },
      rec("no spaces/allowed here", hlc(W)),
    ])).json()) as Push;
    expect(r.results.map((x) => x.code ?? x.status)).toEqual(["accepted", "accepted", "accepted", "accepted", "accepted", "accepted", "bad_object_id"]);
  });
});
