import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";

vi.setConfig({ testTimeout: 60_000 });
import EmbeddedPostgres from "embedded-postgres";
import { SignJWT, importPKCS8 } from "jose";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdir, mkdtemp, readFile, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { serve } from "@hono/node-server";
import { createApp } from "../src/app.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { AppleSignedDataVerifier, InvalidTransaction } from "../src/entitlements.js";

/**
 * The REAL `AppleSignedDataVerifier` (Apple's `SignedDataVerifier`), end to end through the real routes, with transactions and
 * notifications that are signed the way Apple signs them: ES256 JWS, an `x5c` header with leaf, intermediate and root, the
 * Apple marker extensions on the leaf (1.2.840.113635.100.6.11.1) and the intermediate (1.2.840.113635.100.6.2.1).
 *
 * What is NOT Apple here: the root. It is generated for this test and is the only root the verifier is given
 * (`APPLE_ROOT_CERTS_DIR`), so these tests prove the service's own wiring (environments, bundle id, product map, account binding,
 * lapse and revocation handling, chain checks) but not that Apple's real certificates and payloads verify. That still needs a real
 * sandbox purchase (docs/CLOUD_PURCHASE_TEST_PLAN.md). The other billing tests use a fake verifier; these do not.
 */
const PORT = 54433;
const BUNDLE = "skjald.vaerksted.ai";
const DAY = 86400_000;
let pg: EmbeddedPostgres, pool: Pool, server: ReturnType<typeof serve>, base: string, cfg: Config, dir: string;

interface Pki { root: Buffer; rootPem: string; interDer: Buffer; leafDer: Buffer; leafKeyPem: string }
const run = (args: string[], cwd: string) => execFileSync("openssl", args, { cwd, stdio: ["ignore", "pipe", "pipe"] });

/** root -> intermediate (Apple marker) -> leaf (Apple marker), all EC. `markers` leaves the Apple extensions off when false. */
async function makePki(name: string, markers = true): Promise<Pki> {
  const d = path.join(dir, name);
  await mkdir(d, { recursive: true });
  await writeFile(path.join(d, "inter.ext"), `basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\n${markers ? "1.2.840.113635.100.6.2.1=ASN1:NULL\n" : ""}`);
  await writeFile(path.join(d, "leaf.ext"), `basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n${markers ? "1.2.840.113635.100.6.11.1=ASN1:NULL\n" : ""}`);
  run(["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:secp384r1", "-nodes", "-keyout", "root.key", "-out", "root.pem", "-subj", `/CN=Test Root ${name}/O=Skjald test`, "-days", "30", "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign"], d);
  run(["req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:secp384r1", "-nodes", "-keyout", "inter.key", "-out", "inter.csr", "-subj", `/CN=Test Intermediate ${name}/O=Skjald test`], d);
  run(["x509", "-req", "-in", "inter.csr", "-CA", "root.pem", "-CAkey", "root.key", "-CAcreateserial", "-out", "inter.pem", "-days", "30", "-extfile", "inter.ext"], d);
  run(["req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", "leaf.key", "-out", "leaf.csr", "-subj", `/CN=Test Leaf ${name}/O=Skjald test`], d);
  run(["x509", "-req", "-in", "leaf.csr", "-CA", "inter.pem", "-CAkey", "inter.key", "-CAcreateserial", "-out", "leaf.pem", "-days", "30", "-extfile", "leaf.ext"], d);
  const der = (f: string) => run(["x509", "-in", f, "-outform", "DER"], d);
  run(["pkcs8", "-topk8", "-nocrypt", "-in", "leaf.key", "-out", "leaf.pk8"], d);
  return { root: der("root.pem"), rootPem: await readFile(path.join(d, "root.pem"), "utf8"), interDer: der("inter.pem"), leafDer: der("leaf.pem"), leafKeyPem: await readFile(path.join(d, "leaf.pk8"), "utf8") };
}

async function sign(pki: Pki, payload: Record<string, unknown>, chain: Buffer[] = [pki.leafDer, pki.interDer, pki.root]): Promise<string> {
  const key = await importPKCS8(pki.leafKeyPem, "ES256");
  return new SignJWT(payload as never).setProtectedHeader({ alg: "ES256", x5c: chain.map((c) => c.toString("base64")), typ: "JWT" }).sign(key);
}

let apple: Pki;           // the trusted one
let stranger: Pki;        // a valid-looking chain to a root the service does not trust
let noMarkers: Pki;       // a chain without Apple's extensions (its root is trusted only by the one test that says so)

interface Tx { orig: string; product?: string; days?: number; token?: string | null; env?: "Sandbox" | "Production" | "Xcode"; revoked?: boolean; bundle?: string; purchasedDaysAgo?: number }
const txPayload = (o: Tx) => {
  const t = Date.now();
  return {
    transactionId: `t-${randomUUID()}`,
    originalTransactionId: o.orig,
    bundleId: o.bundle ?? BUNDLE,
    productId: o.product ?? "3002",
    purchaseDate: t - (o.purchasedDaysAgo ?? 0) * DAY,
    originalPurchaseDate: t - (o.purchasedDaysAgo ?? 0) * DAY,
    expiresDate: t + (o.days ?? 30) * DAY,
    quantity: 1,
    type: "Auto-Renewable Subscription",
    inAppOwnershipType: "PURCHASED",
    signedDate: t,
    environment: o.env ?? "Sandbox",
    ...(o.token ? { appAccountToken: o.token } : {}),
    ...(o.revoked ? { revocationDate: t, revocationReason: 0 } : {}),
  };
};
const signTx = (o: Tx, pki = apple) => sign(pki, txPayload(o));

async function signNote(o: { type: string; subtype?: string; tx: Tx; willRenew?: boolean; env?: "Sandbox" | "Production"; bundle?: string }, pki = apple): Promise<string> {
  const env = o.env ?? "Sandbox";
  const tx = await signTx({ ...o.tx, env });
  const renewal = await sign(pki, { originalTransactionId: o.tx.orig, productId: o.tx.product ?? "3002", autoRenewProductId: o.tx.product ?? "3002", autoRenewStatus: o.willRenew === false ? 0 : 1, environment: env, signedDate: Date.now() });
  return sign(pki, {
    notificationType: o.type,
    ...(o.subtype ? { subtype: o.subtype } : {}),
    notificationUUID: randomUUID(),
    version: "2.0",
    signedDate: Date.now(),
    data: { environment: env, bundleId: o.bundle ?? BUNDLE, bundleVersion: "1", signedTransactionInfo: tx, signedRenewalInfo: renewal, status: 1 },
  });
}

beforeAll(async () => {
  dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-realapple-"));
  apple = await makePki("trusted");
  stranger = await makePki("stranger");
  noMarkers = await makePki("nomarkers", false);
  const roots = path.join(dir, "roots");
  await mkdir(roots);
  await writeFile(path.join(roots, "test-root.cer"), apple.root);
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: PORT, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  cfg = loadConfig({
    DATABASE_URL: `postgres://t:t@localhost:${PORT}/t`,
    OPENROUTER_API_KEY: "x",
    API_KEYS: "skjald:static-key",
    DATA_DIR: path.join(dir, "data"),
    DEV_LOGIN: "1",
    TRUST_PROXY: "true",
    INSTALL_JOBS_PER_HOUR: "1000",
    // The product ids of App Store Connect and of Skjald.storekit.
    APPLE_PRODUCT_TIERS: JSON.stringify({ "3002": "personal", "3003": "business" }),
    APPLE_ROOT_CERTS_DIR: roots,
    APPLE_BUNDLE_ID: BUNDLE,
    APPLE_ALLOW_SANDBOX: "true",
    APPLE_APP_ID: "1234567890",
  });
  pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
  // No `apple` dep: createApp builds the real AppleSignedDataVerifier from the config, as production does.
  server = serve({ fetch: createApp(pool, cfg).fetch, port: 0 });
  base = `http://localhost:${(server.address() as { port: number }).port}`;
}, 180_000);

afterAll(async () => {
  server?.close();
  await pool?.end();
  await pg?.stop();
});

let n = 0;
interface Acct { id: string; token: string; appAccountToken: string; h: Record<string, string> }
async function newAccount(): Promise<Acct> {
  const res = await fetch(`${base}/v1/auth/dev`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ email: `real${++n}-${randomUUID().slice(0, 6)}@example.com` }) });
  expect(res.status).toBe(200);
  const j = (await res.json()) as { token: string; account: { id: string; appAccountToken: string } };
  return { id: j.account.id, token: j.token, appAccountToken: j.account.appAccountToken, h: { Authorization: `Bearer ${j.token}` } };
}
const json = { "content-type": "application/json" };
const put = (a: Acct, signedTransaction: string) => fetch(`${base}/v1/entitlements/apple`, { method: "PUT", headers: { ...a.h, ...json }, body: JSON.stringify({ signedTransaction }) });
const notify = (signedPayload: string) => fetch(`${base}/v1/apple/notifications`, { method: "POST", headers: json, body: JSON.stringify({ signedPayload }) });
interface Me { tier: { id: string } | null; subscription: { status: string; expiresAt: string; willRenew: boolean } | null }
const me = async (a: Acct) => (await (await fetch(`${base}/v1/me`, { headers: a.h })).json()) as Me;

describe("the real verifier, a purchase signed like Apple's", () => {
  it("registers a sandbox purchase for product 3002 and 3003: the plan, the period, the environment", async () => {
    const a = await newAccount();
    const o = `real-${randomUUID()}`;
    const r = await put(a, await signTx({ orig: o, product: "3002", token: a.appAccountToken }));
    expect(r.status).toBe(200);
    expect(await r.json()).toMatchObject({ tier: { id: "personal" }, status: "active", willRenew: true });
    expect(await me(a)).toMatchObject({ tier: { id: "personal" }, subscription: { status: "active" } });
    expect((await pool.query("SELECT environment, account_id, product_id FROM subscriptions WHERE original_transaction_id = $1", [o])).rows[0]).toEqual({ environment: "sandbox", account_id: a.id, product_id: "3002" });
    const b = await newAccount();
    const rb = await put(b, await signTx({ orig: `real-${randomUUID()}`, product: "3003", token: b.appAccountToken }));
    expect(await rb.json()).toMatchObject({ tier: { id: "business" } });
  });

  it("a Production purchase verifies with APPLE_APP_ID set, and stores production", async () => {
    const a = await newAccount();
    const o = `real-${randomUUID()}`;
    expect((await put(a, await signTx({ orig: o, env: "Production", token: a.appAccountToken }))).status).toBe(200);
    expect((await pool.query("SELECT environment FROM subscriptions WHERE original_transaction_id = $1", [o])).rows[0].environment).toBe("production");
  });

  it("is idempotent for the same account (Restore), and 409 for a second account or another account's token", async () => {
    const a = await newAccount();
    const b = await newAccount();
    const o = `real-${randomUUID()}`;
    const jws = await signTx({ orig: o, token: a.appAccountToken });
    expect((await put(a, jws)).status).toBe(200);
    expect((await put(a, jws)).status).toBe(200);                       // Restore on the same account
    expect((await pool.query("SELECT count(*)::int AS n FROM subscriptions WHERE original_transaction_id = $1", [o])).rows[0].n).toBe(1);
    const other = await put(b, jws);                                    // the same Apple subscription from another Skjald account
    expect(other.status).toBe(409);
    expect(await other.json()).toMatchObject({ error: expect.stringContaining("another account") });
    // A purchase made with a's appAccountToken, presented by b: the token ties it to a.
    const stolen = await put(b, await signTx({ orig: `real-${randomUUID()}`, token: a.appAccountToken }));
    expect(stolen.status).toBe(409);
    expect((await me(b)).tier).toBeNull();
    expect((await me(a)).tier?.id).toBe("personal");
  });

  it("after the account is deleted its subscription is gone from the service, and a NEW account cannot re-bind it (token mismatch): recorded, a product decision", async () => {
    const a = await newAccount();
    const o = `real-${randomUUID()}`;
    const jws = await signTx({ orig: o, token: a.appAccountToken });
    expect((await put(a, jws)).status).toBe(200);
    const del = await fetch(`${base}/v1/accounts/me`, { method: "DELETE", headers: a.h });
    expect(del.status).toBe(204);
    expect((await pool.query("SELECT count(*)::int AS n FROM subscriptions WHERE original_transaction_id = $1", [o])).rows[0].n).toBe(0);
    const b = await newAccount();
    expect((await put(b, jws)).status).toBe(409);
  });

  it("a purchase made without an appAccountToken still binds to the account that registers it", async () => {
    const a = await newAccount();
    expect((await put(a, await signTx({ orig: `real-${randomUUID()}` }))).status).toBe(200);
    expect((await me(a)).tier?.id).toBe("personal");
  });

  it("lapse: an expired transaction binds but gives no plan; a renewal registered later brings it back", async () => {
    const a = await newAccount();
    const o = `real-${randomUUID()}`;
    expect((await put(a, await signTx({ orig: o, token: a.appAccountToken, days: -1, purchasedDaysAgo: 31 }))).status).toBe(200);
    expect(await me(a)).toMatchObject({ tier: null, subscription: { status: "expired" } });
    // The renewal (a new period of the same original transaction), as StoreKit signs it on the next launch.
    const renewed = await put(a, await signTx({ orig: o, token: a.appAccountToken, days: 30 }));
    expect(renewed.status).toBe(200);
    expect(await me(a)).toMatchObject({ tier: { id: "personal" }, subscription: { status: "active" } });
  });

  it("revocation: a refunded transaction gives no plan, and an older active copy cannot bring it back", async () => {
    const a = await newAccount();
    const o = `real-${randomUUID()}`;
    expect((await put(a, await signTx({ orig: o, token: a.appAccountToken }))).status).toBe(200);
    expect((await me(a)).tier?.id).toBe("personal");
    const refunded = await put(a, await signTx({ orig: o, token: a.appAccountToken, revoked: true }));
    expect(await refunded.json()).toMatchObject({ status: "revoked" });
    expect((await me(a)).tier).toBeNull();
    expect((await put(a, await signTx({ orig: o, token: a.appAccountToken }))).status).toBe(200);   // a stale copy on a device
    expect(await me(a)).toMatchObject({ tier: null, subscription: { status: "revoked" } });
  });
});

describe("the real verifier refuses what it must", () => {
  const expect422 = async (jws: string) => {
    const a = await newAccount();
    expect((await put(a, jws)).status).toBe(422);
    expect((await me(a)).tier).toBeNull();
  };

  it("a chain to a root the service does not trust", async () => expect422(await signTx({ orig: `x-${randomUUID()}` }, stranger)));
  it("a chain without Apple's marker extensions, even when its root IS trusted", async () => {
    const rootsDir = path.join(dir, "roots-nomarkers");
    await mkdir(rootsDir);
    await writeFile(path.join(rootsDir, "r.cer"), noMarkers.root);
    const v = new AppleSignedDataVerifier({ ...cfg, APPLE_ROOT_CERTS_DIR: rootsDir });
    await expect(v.verify(await signTx({ orig: "m1" }, noMarkers))).rejects.toBeInstanceOf(InvalidTransaction);
    // Control: the same construction with the markers verifies, so the markers are what failed.
    const ok = new AppleSignedDataVerifier({ ...cfg, APPLE_ROOT_CERTS_DIR: path.join(dir, "roots") });
    expect((await ok.verify(await signTx({ orig: "m2" }))).originalTransactionId).toBe("m2");
  });
  it("a tampered payload (the signature no longer matches)", async () => {
    const jws = await signTx({ orig: `x-${randomUUID()}` });
    const [h, p, s] = jws.split(".");
    const body = JSON.parse(Buffer.from(p, "base64url").toString());
    body.expiresDate = body.expiresDate + 365 * DAY;
    await expect422(`${h}.${Buffer.from(JSON.stringify(body)).toString("base64url")}.${s}`);
  });
  it("a chain of two certificates instead of three", async () => expect422(await sign(apple, txPayload({ orig: `x-${randomUUID()}` }), [apple.leafDer, apple.interDer])));
  it("another app's bundle id", async () => expect422(await signTx({ orig: `x-${randomUUID()}`, bundle: "com.other.app" })));
  it("an Xcode (StoreKit configuration) transaction: debug builds must never reach a plan", async () => expect422(await signTx({ orig: `x-${randomUUID()}`, env: "Xcode" })));
  it("a product that is not in APPLE_PRODUCT_TIERS", async () => expect422(await signTx({ orig: `x-${randomUUID()}`, product: "9999" })));
  it("not a JWS at all", async () => expect422("this-is-not-a-signed-transaction"));
  it("a sandbox transaction when APPLE_ALLOW_SANDBOX is false, and a production one without APPLE_APP_ID", async () => {
    const roots = path.join(dir, "roots");
    const noSandbox = new AppleSignedDataVerifier({ ...cfg, APPLE_ALLOW_SANDBOX: "false", APPLE_ROOT_CERTS_DIR: roots });
    await expect(noSandbox.verify(await signTx({ orig: "s1", env: "Sandbox" }))).rejects.toBeInstanceOf(InvalidTransaction);
    expect((await noSandbox.verify(await signTx({ orig: "s2", env: "Production" }))).environment).toBe("Production");
    const sandboxOnly = new AppleSignedDataVerifier({ ...cfg, APPLE_APP_ID: undefined, APPLE_ROOT_CERTS_DIR: roots });
    await expect(sandboxOnly.verify(await signTx({ orig: "s3", env: "Production" }))).rejects.toBeInstanceOf(InvalidTransaction);
  });
});

describe("the real verifier, App Store Server Notifications V2", () => {
  it("SUBSCRIBED before the app registers, then the app's PUT attaches the account; DID_RENEW, REFUND and EXPIRED follow", async () => {
    const a = await newAccount();
    const o = `real-${randomUUID()}`;
    const tx: Tx = { orig: o, token: a.appAccountToken };
    expect((await notify(await signNote({ type: "SUBSCRIBED", subtype: "INITIAL_BUY", tx }))).status).toBe(200);
    // The service found the account through appAccountToken before the app said anything.
    expect(await me(a)).toMatchObject({ tier: { id: "personal" }, subscription: { status: "active" } });
    expect((await put(a, await signTx(tx))).status).toBe(200);
    const renewed = await notify(await signNote({ type: "DID_RENEW", tx: { ...tx, days: 60 } }));
    expect(renewed.status).toBe(200);
    expect(Date.parse((await me(a)).subscription!.expiresAt)).toBeGreaterThan(Date.now() + 45 * DAY);
    expect((await notify(await signNote({ type: "DID_CHANGE_RENEWAL_STATUS", subtype: "AUTO_RENEW_DISABLED", tx, willRenew: false }))).status).toBe(200);
    expect((await me(a)).subscription?.willRenew).toBe(false);
    expect((await notify(await signNote({ type: "REFUND", tx: { ...tx, revoked: true } }))).status).toBe(200);
    expect(await me(a)).toMatchObject({ tier: null, subscription: { status: "revoked" } });
  });

  it("EXPIRED ends the plan", async () => {
    const a = await newAccount();
    const o = `real-${randomUUID()}`;
    const tx: Tx = { orig: o, token: a.appAccountToken };
    expect((await put(a, await signTx(tx))).status).toBe(200);
    expect((await notify(await signNote({ type: "EXPIRED", subtype: "VOLUNTARY", tx: { ...tx, days: -1, purchasedDaysAgo: 31 }, willRenew: false }))).status).toBe(200);
    expect(await me(a)).toMatchObject({ tier: null, subscription: { status: "expired" } });
  });

  it("400 for a notification signed by an untrusted chain, for another bundle id, and for garbage", async () => {
    const tx: Tx = { orig: `real-${randomUUID()}` };
    expect((await notify(await signNote({ type: "SUBSCRIBED", tx }, stranger))).status).toBe(400);
    expect((await notify(await signNote({ type: "SUBSCRIBED", tx, bundle: "com.other.app" }))).status).toBe(400);
    expect((await notify("garbage-garbage-garbage")).status).toBe(400);
    expect((await pool.query("SELECT count(*)::int AS n FROM subscriptions WHERE original_transaction_id = $1", [tx.orig])).rows[0].n).toBe(0);
  });
});
