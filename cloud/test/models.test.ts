import { createHash } from "node:crypto";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { OpenAPIHono } from "@hono/zod-openapi";
import { beforeAll, describe, expect, it } from "vitest";
import type { Config } from "../src/config.js";
import { loadConfig } from "../src/config.js";
import type { Ctx, Env } from "../src/context.js";
import type { Pool } from "../src/db.js";
import { allowedEmails, parseManifest, parseRange, registerModelRoutes } from "../src/routes/models.js";

// The hviske download routes (src/routes/models.ts). The one database query (an account's email) is a stub,
// so these run without Postgres.

const FILES: Record<string, string> = {
  "encoder.onnx": "ENCODER-BYTES",
  "encoder.onnx.data": "0123456789ABCDEF",
  "config.json": '{"a":1}',
};
const sha = (s: string) => createHash("sha256").update(s).digest("hex");

let dir: string;
const EMAILS: Record<string, string | null> = { partner: "Partner@Example.com", stranger: "someone@else.com", noemail: null };

function appFor(opts: { modelDir?: string; allowed?: string }) {
  const cfg: Config = loadConfig({
    DATABASE_URL: "postgres://t:t@localhost:5432/t",
    OPENROUTER_API_KEY: "x",
    API_KEYS: "skjald:k",
    DATA_DIR: "/tmp/skjald-test",
    ...(opts.modelDir ? { HVISKE_MODEL_DIR: opts.modelDir } : {}),
    HVISKE_ALLOWED_EMAILS: opts.allowed ?? " partner@example.com , other@example.com ",
  });
  const pool = { query: async (_sql: string, args: unknown[]) => ({ rows: args[0] in EMAILS ? [{ email: EMAILS[args[0] as string] }] : [] }) } as unknown as Pool;
  const app = new OpenAPIHono<Env>();
  app.use("*", async (c, next) => {
    const a = c.req.header("x-test-account");
    if (a) c.set("accountId", a);
    await next();
  });
  registerModelRoutes(app, { pool, cfg, now: () => new Date(), apple: null } as Ctx);
  return app;
}
const get = (app: ReturnType<typeof appFor>, url: string, headers: Record<string, string> = {}) => app.request(url, { headers });
const partner = { "x-test-account": "partner" };

beforeAll(() => {
  dir = mkdtempSync(path.join(tmpdir(), "hviske-"));
  for (const [n, c] of Object.entries(FILES)) writeFileSync(path.join(dir, n), c);
  writeFileSync(
    path.join(dir, "manifest.json"),
    JSON.stringify({ model: "hviske-v5-tiny", files: Object.entries(FILES).map(([name, c]) => ({ name, bytes: c.length, sha256: sha(c) })) }),
  );
  writeFileSync(path.join(dir, "secret.txt"), "not in the manifest");
});

describe("who may download", () => {
  it("is nobody when the service does not offer the model", async () => {
    const res = await get(appFor({}), "/v1/models/hviske", partner);
    expect(res.status).toBe(404);
    expect((await res.json()).code).toBe("not_offered");
  });

  it("needs a signed-in account, not a static key", async () => {
    const res = await get(appFor({ modelDir: dir }), "/v1/models/hviske");
    expect(res.status).toBe(403);
    expect((await res.json()).code).toBe("account_required");
  });

  it("refuses an account that is not on the list, and one with no email", async () => {
    const app = appFor({ modelDir: dir });
    for (const who of ["stranger", "noemail", "unknown-account"]) {
      const res = await get(app, "/v1/models/hviske", { "x-test-account": who });
      expect(res.status, who).toBe(403);
      expect((await res.json()).code, who).toBe("not_allowed");
    }
  });

  it("lets any signed-in account in when the list is \"*\", but still not a request with no account", async () => {
    const app = appFor({ modelDir: dir, allowed: "*" });
    const res = await get(app, "/v1/models/hviske", { "x-test-account": "stranger" });
    expect(res.status).toBe(200);
    const anon = await get(app, "/v1/models/hviske");
    expect(anon.status).toBe(403);
    expect((await anon.json()).code).toBe("account_required");
  });

  it("refuses everyone when the list is empty", async () => {
    const res = await get(appFor({ modelDir: dir, allowed: "" }), "/v1/models/hviske", partner);
    expect(res.status).toBe(403);
  });

  it("accepts a listed address whatever its case", async () => {
    expect((await get(appFor({ modelDir: dir }), "/v1/models/hviske", partner)).status).toBe(200);
  });
});

describe("the manifest and the files", () => {
  const app = () => appFor({ modelDir: dir });

  it("lists every file with its size and hash", async () => {
    const m = await (await get(app(), "/v1/models/hviske", partner)).json();
    expect(m.model).toBe("hviske-v5-tiny");
    expect(m.files).toHaveLength(3);
    expect(m.files[0]).toEqual({ name: "encoder.onnx", bytes: FILES["encoder.onnx"].length, sha256: sha(FILES["encoder.onnx"]) });
  });

  it("serves a whole file", async () => {
    const res = await get(app(), "/v1/models/hviske/files/encoder.onnx.data", partner);
    expect(res.status).toBe(200);
    expect(res.headers.get("accept-ranges")).toBe("bytes");
    expect(res.headers.get("content-length")).toBe(String(FILES["encoder.onnx.data"].length));
    expect(await res.text()).toBe(FILES["encoder.onnx.data"]);
  });

  it("resumes with a range", async () => {
    const res = await get(app(), "/v1/models/hviske/files/encoder.onnx.data", { ...partner, range: "bytes=10-" });
    expect(res.status).toBe(206);
    expect(res.headers.get("content-range")).toBe("bytes 10-15/16");
    expect(await res.text()).toBe("ABCDEF");
    const mid = await get(app(), "/v1/models/hviske/files/encoder.onnx.data", { ...partner, range: "bytes=2-4" });
    expect(await mid.text()).toBe("234");
  });

  it("refuses a range past the end", async () => {
    const res = await get(app(), "/v1/models/hviske/files/config.json", { ...partner, range: "bytes=500-" });
    expect(res.status).toBe(416);
  });

  it("opens only what the manifest lists", async () => {
    for (const name of ["secret.txt", "manifest.json", "..%2Fmanifest.json", "%2e%2e%2fsecret.txt", "nope"]) {
      const res = await get(app(), `/v1/models/hviske/files/${name}`, partner);
      expect(res.status, name).toBe(404);
    }
  });

  it("does not serve a file for someone who may not download", async () => {
    const res = await get(app(), "/v1/models/hviske/files/config.json", { "x-test-account": "stranger" });
    expect(res.status).toBe(403);
  });

  it("is unavailable, not wrong, when the manifest is missing or a file changed size", async () => {
    const empty = mkdtempSync(path.join(tmpdir(), "hviske-empty-"));
    expect((await get(appFor({ modelDir: empty }), "/v1/models/hviske", partner)).status).toBe(503);

    const bad = mkdtempSync(path.join(tmpdir(), "hviske-bad-"));
    writeFileSync(path.join(bad, "config.json"), "twelve bytes!");
    writeFileSync(path.join(bad, "manifest.json"), JSON.stringify({ model: "m", files: [{ name: "config.json", bytes: 3, sha256: sha("x") }] }));
    expect((await get(appFor({ modelDir: bad }), "/v1/models/hviske/files/config.json", partner)).status).toBe(503);
  });
});

describe("the helpers", () => {
  it("reads the allow list", () => {
    expect([...allowedEmails(" A@x.com, b@Y.com ,,")]).toEqual(["a@x.com", "b@y.com"]);
    expect(allowedEmails(undefined).size).toBe(0);
  });

  it("accepts only a manifest of plain names with real sizes and hashes", () => {
    const ok = { model: "m", files: [{ name: "a.onnx", bytes: 5, sha256: sha("a") }] };
    expect(parseManifest(ok)).toEqual(ok);
    expect(parseManifest({ ...ok, files: [{ ...ok.files[0], name: "../a" }] })).toBeNull();
    expect(parseManifest({ ...ok, files: [{ ...ok.files[0], name: "a/b" }] })).toBeNull();
    expect(parseManifest({ ...ok, files: [{ ...ok.files[0], bytes: 0 }] })).toBeNull();
    expect(parseManifest({ ...ok, files: [{ ...ok.files[0], sha256: "xyz" }] })).toBeNull();
    expect(parseManifest({ ...ok, files: [ok.files[0], ok.files[0]] })).toBeNull();
    expect(parseManifest({ model: "m", files: [] })).toBeNull();
    expect(parseManifest(null)).toBeNull();
  });

  it("parses one range", () => {
    expect(parseRange(undefined, 10)).toBe("none");
    expect(parseRange("bytes=3-", 10)).toEqual({ start: 3, end: 9 });
    expect(parseRange("bytes=3-5", 10)).toEqual({ start: 3, end: 5 });
    expect(parseRange("bytes=3-99", 10)).toEqual({ start: 3, end: 9 });
    expect(parseRange("bytes=10-", 10)).toBeNull();
    expect(parseRange("bytes=-5", 10)).toBeNull();
    expect(parseRange("bytes=1-2,4-5", 10)).toBeNull();
  });
});
