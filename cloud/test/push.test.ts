import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";
import type EmbeddedPostgres from "embedded-postgres";
import { createVerify, generateKeyPairSync } from "node:crypto";
import http2 from "node:http2";
import type { AddressInfo } from "node:net";
import type { Config } from "../src/config.js";
import type { Pool } from "../src/db.js";
import { registerDeviceRoutes } from "../src/routes/devices.js";
import { notifyJobFinished, setPushSettingsForTest } from "../src/push.js";
import { registry } from "../src/metrics.js";
import { bareApp, newAccount, startDb } from "./helpers-s5.js";

let pg: EmbeddedPostgres, pool: Pool, cfg: Config, app: ReturnType<typeof bareApp>, a1: string, a2: string;
let fake: http2.Http2Server, fakeUrl: string;
const received: Array<{ path: string; headers: http2.IncomingHttpHeaders; body: string }> = [];
const respond = new Map<string, { status: number; reason?: string }>();
const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
const pem = privateKey.export({ type: "pkcs8", format: "pem" }) as string;
const tok = (n: number) => String(n).padStart(2, "0").repeat(32); // 64 hex chars

beforeAll(async () => {
  ({ pg, pool, cfg } = await startDb());
  app = bareApp(registerDeviceRoutes, pool, cfg);
  a1 = await newAccount(pool);
  a2 = await newAccount(pool);
  fake = http2.createServer((req, res) => {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => {
      received.push({ path: req.url!, headers: req.headers, body });
      const r = respond.get(req.url!.split("/").pop()!) ?? { status: 200 };
      res.writeHead(r.status, { "content-type": "application/json" });
      res.end(r.reason ? JSON.stringify({ reason: r.reason }) : "");
    });
  });
  await new Promise<void>((r) => fake.listen(0, "127.0.0.1", r));
  fakeUrl = `http://127.0.0.1:${(fake.address() as AddressInfo).port}`;
}, 120_000);
afterAll(async () => {
  setPushSettingsForTest(undefined);
  fake?.close();
  await pool?.end();
  await pg?.stop();
});
beforeEach(() => {
  received.length = 0;
  respond.clear();
});

const call = (method: "PUT" | "DELETE", body: unknown, acct: string | null = a1) =>
  app.request("/v1/devices/push", { method, headers: { "content-type": "application/json", ...(acct ? { "x-test-account": acct } : {}) }, body: JSON.stringify(body) });
const configure = () => setPushSettingsForTest({ keyP8: pem, keyId: "KEY1234567", teamId: "TEAM123456", topic: "skjald.vaerksted.ai", baseUrlOverride: fakeUrl });
const metric = async (result: string) => {
  const m = (await registry.getMetricsAsJSON()).find((x) => x.name === "skjald_push_total")!;
  return (m.values as Array<{ value: number; labels: { result: string } }>).filter((v) => v.labels.result === result).reduce((n, v) => n + v.value, 0);
};

describe("device registration", () => {
  it("upserts by token, moves it to the registering account, deletes only your own", async () => {
    expect((await call("PUT", { platform: "ios", token: tok(1), environment: "development" })).status).toBe(204);
    expect((await call("PUT", { platform: "ios", token: tok(1).toUpperCase(), environment: "production" })).status).toBe(204);
    let rows = (await pool.query("SELECT account_id, environment FROM push_tokens WHERE token = $1", [tok(1)])).rows;
    expect(rows).toEqual([{ account_id: a1, environment: "production" }]);
    expect((await call("PUT", { platform: "ios", token: tok(1), environment: "production" }, a2)).status).toBe(204);
    rows = (await pool.query("SELECT account_id FROM push_tokens WHERE token = $1", [tok(1)])).rows;
    expect(rows[0].account_id).toBe(a2);
    expect((await call("DELETE", { token: tok(1) }, a1)).status).toBe(204);
    expect((await pool.query("SELECT 1 FROM push_tokens WHERE token = $1", [tok(1)])).rowCount).toBe(1);
    expect((await call("DELETE", { token: tok(1) }, a2)).status).toBe(204);
    expect((await pool.query("SELECT 1 FROM push_tokens WHERE token = $1", [tok(1)])).rowCount).toBe(0);
  });
  it("validates the body and refuses a static key", async () => {
    expect((await call("PUT", { platform: "android", token: tok(2), environment: "production" })).status).toBe(400);
    expect((await call("PUT", { platform: "ios", token: "not hex!", environment: "production" })).status).toBe(400);
    expect((await call("PUT", { platform: "ios", token: tok(2), environment: "staging" })).status).toBe(400);
    expect((await call("PUT", { platform: "ios", token: tok(2), environment: "production" }, null)).status).toBe(403);
    expect((await call("DELETE", { token: tok(2) }, null)).status).toBe(403);
  });
  it("tokens go when the account goes", async () => {
    const a = await newAccount(pool);
    await call("PUT", { platform: "ios", token: tok(3), environment: "production" }, a);
    await pool.query("DELETE FROM accounts WHERE id = $1", [a]);
    expect((await pool.query("SELECT 1 FROM push_tokens WHERE token = $1", [tok(3)])).rowCount).toBe(0);
  });
});

describe("notifyJobFinished", () => {
  it("sends the exact payload with the right headers and a verifiable ES256 JWT", async () => {
    configure();
    const a = await newAccount(pool);
    await call("PUT", { platform: "ios", token: tok(10), environment: "development" }, a);
    await notifyJobFinished(pool, { id: "job-1", accountId: a }, "done");
    expect(received).toHaveLength(1);
    const r = received[0]!;
    expect(r.path).toBe(`/3/device/${tok(10)}`);
    expect(r.headers["apns-topic"]).toBe("skjald.vaerksted.ai");
    expect(r.headers["apns-push-type"]).toBe("alert");
    expect(r.headers["apns-priority"]).toBe("10");
    expect(JSON.parse(r.body)).toEqual({ aps: { alert: { title: "Your meeting is ready" }, "content-available": 1 }, jobId: "job-1" });
    const jwt = String(r.headers.authorization).replace(/^bearer /, "");
    const [h, c, s] = jwt.split(".") as [string, string, string];
    expect(JSON.parse(Buffer.from(h, "base64url").toString())).toEqual({ alg: "ES256", kid: "KEY1234567" });
    const claims = JSON.parse(Buffer.from(c, "base64url").toString());
    expect(claims.iss).toBe("TEAM123456");
    expect(Math.abs(claims.iat - Date.now() / 1000)).toBeLessThan(30);
    const ok = createVerify("SHA256").update(`${h}.${c}`).verify({ key: publicKey, dsaEncoding: "ieee-p1363" }, Buffer.from(s, "base64url"));
    expect(ok).toBe(true);
    // second send reuses the cached JWT
    await notifyJobFinished(pool, { id: "job-2", accountId: a }, "failed");
    expect(received[1]!.headers.authorization).toBe(r.headers.authorization);
    expect(JSON.parse(received[1]!.body).aps.alert.title).toBe("Your meeting could not be written up");
  });

  it("sends nothing for cancelled, a static key, or an account without devices; no text ever in the payload", async () => {
    configure();
    const a = await newAccount(pool);
    await call("PUT", { platform: "ios", token: tok(11), environment: "production" }, a);
    await notifyJobFinished(pool, { id: "j", accountId: a }, "cancelled");
    await notifyJobFinished(pool, { id: "j", accountId: null }, "done");
    await notifyJobFinished(pool, { id: "j", accountId: await newAccount(pool) }, "done");
    expect(received).toHaveLength(0);
    await notifyJobFinished(pool, { id: "j", accountId: a }, "done");
    expect(Object.keys(JSON.parse(received[0]!.body)).sort()).toEqual(["aps", "jobId"]);
  });

  it("deletes tokens APNs reports dead, keeps the others, and never throws on failure", async () => {
    configure();
    const a = await newAccount(pool);
    for (const n of [20, 21, 22, 23]) await call("PUT", { platform: "ios", token: tok(n), environment: "development" }, a);
    respond.set(tok(20), { status: 400, reason: "BadDeviceToken" });
    respond.set(tok(21), { status: 410, reason: "Unregistered" });
    respond.set(tok(22), { status: 500, reason: "InternalServerError" });
    const before = await metric("invalid_token");
    await expect(notifyJobFinished(pool, { id: "j", accountId: a }, "done")).resolves.toBeUndefined();
    const left = (await pool.query("SELECT token FROM push_tokens WHERE account_id = $1 ORDER BY token", [a])).rows.map((r) => r.token);
    expect(left).toEqual([tok(22), tok(23)]);
    expect((await metric("invalid_token")) - before).toBe(2);
  });

  it("caps to 5 devices", async () => {
    configure();
    const a = await newAccount(pool);
    for (let n = 30; n < 38; n++) await call("PUT", { platform: "ios", token: tok(n), environment: "production" }, a);
    await notifyJobFinished(pool, { id: "j", accountId: a }, "done");
    expect(received).toHaveLength(5);
  });

  it("is a no-op without a key (and with an unreachable server it still does not throw)", async () => {
    const a = await newAccount(pool);
    await call("PUT", { platform: "ios", token: tok(40), environment: "production" }, a);
    setPushSettingsForTest(null);
    const before = await metric("skipped");
    await notifyJobFinished(pool, { id: "j", accountId: a }, "done");
    await notifyJobFinished(pool, { id: "j", accountId: a }, "done");
    expect(received).toHaveLength(0);
    expect((await metric("skipped")) - before).toBe(2);
    setPushSettingsForTest({ keyP8: pem, keyId: "K", teamId: "T", topic: "x", baseUrlOverride: "http://127.0.0.1:1" });
    await expect(notifyJobFinished(pool, { id: "j", accountId: a }, "done")).resolves.toBeUndefined();
    expect(await pool.query("SELECT 1 FROM push_tokens WHERE token = $1", [tok(40)])).toHaveProperty("rowCount", 1);
  });
});
