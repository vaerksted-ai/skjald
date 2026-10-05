import { createReadStream } from "node:fs";
import { readFile, stat } from "node:fs/promises";
import path from "node:path";
import { Readable } from "node:stream";
import type { App, Ctx } from "../context.js";
import { log } from "../log.js";

/**
 * hviske, the Danish speech model, for design partners only.
 *
 * Its weights are CC BY-NC 4.0 and gated on Hugging Face; syv.ai allows them for the design partners and
 * not for the public. So they are not on a public mirror (docs/MODEL_HOSTING.md): the app asks this service,
 * signed in, and only accounts on `HVISKE_ALLOWED_EMAILS` get them.
 *
 *   GET /v1/models/hviske                  -> {model, files: [{name, bytes, sha256}]}
 *   GET /v1/models/hviske/files/:name      -> the file; `Range: bytes=N-` resumes a stopped download
 *
 * `HVISKE_MODEL_DIR` holds the files and a `manifest.json` in the first shape above (`scripts/hviske-manifest.sh`
 * writes it). Unset: both routes answer 404, as if the service did not offer it.
 */

export interface ManifestFile {
  name: string;
  bytes: number;
  sha256: string;
}
export interface Manifest {
  model: string;
  files: ManifestFile[];
}

const SAFE_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]*$/;
const SHA256 = /^[0-9a-f]{64}$/;

/** The addresses allowed to download, from a comma-separated list; case does not matter. */
export function allowedEmails(raw: string | undefined): Set<string> {
  return new Set(
    (raw ?? "")
      .split(",")
      .map((e) => e.trim().toLowerCase())
      .filter(Boolean),
  );
}

/** A manifest the route can trust: plain file names (never a path), sizes and hashes of the right shape. */
export function parseManifest(raw: unknown): Manifest | null {
  if (!raw || typeof raw !== "object") return null;
  const m = raw as { model?: unknown; files?: unknown };
  if (typeof m.model !== "string" || !SAFE_NAME.test(m.model) || !Array.isArray(m.files) || m.files.length === 0) return null;
  const files: ManifestFile[] = [];
  for (const f of m.files) {
    const e = f as Partial<ManifestFile>;
    if (typeof e?.name !== "string" || !SAFE_NAME.test(e.name)) return null;
    if (typeof e.bytes !== "number" || !Number.isInteger(e.bytes) || e.bytes <= 0) return null;
    if (typeof e.sha256 !== "string" || !SHA256.test(e.sha256)) return null;
    files.push({ name: e.name, bytes: e.bytes, sha256: e.sha256 });
  }
  if (new Set(files.map((f) => f.name)).size !== files.length) return null;
  return { model: m.model, files };
}

/** `bytes=N-` or `bytes=N-M` against a file of `size` bytes; null when it is not one range or does not fit. */
export function parseRange(header: string | undefined, size: number): { start: number; end: number } | null | "none" {
  if (!header) return "none";
  const m = /^bytes=(\d+)-(\d*)$/.exec(header.trim());
  if (!m) return null;
  const start = Number(m[1]);
  const end = m[2] === "" ? size - 1 : Math.min(Number(m[2]), size - 1);
  if (start >= size || start > end) return null;
  return { start, end };
}

export function registerModelRoutes(app: App, ctx: Ctx): void {
  const dir = ctx.cfg.HVISKE_MODEL_DIR;
  const allowed = allowedEmails(ctx.cfg.HVISKE_ALLOWED_EMAILS);
  // "*" lets any signed-in account download (every TestFlight tester is a design partner); a signed-in account is still required.
  const everyone = allowed.has("*");

  /** null when the caller may download; otherwise the answer to send. */
  async function gate(accountId: string | undefined): Promise<{ status: 403 | 404; body: { error: string; code: string } } | null> {
    if (!dir) return { status: 404, body: { error: "This model is not offered here.", code: "not_offered" } };
    if (!accountId) return { status: 403, body: { error: "Sign in to Skjald Cloud to download this model.", code: "account_required" } };
    if (everyone) return null;
    const { rows } = await ctx.pool.query<{ email: string | null }>("SELECT email FROM accounts WHERE id = $1", [accountId]);
    const email = rows[0]?.email?.toLowerCase();
    if (!email || !allowed.has(email)) {
      return { status: 403, body: { error: "The Danish model is only available to design partners. Ask us for access.", code: "not_allowed" } };
    }
    return null;
  }

  async function loadManifest(): Promise<Manifest | null> {
    try {
      return parseManifest(JSON.parse(await readFile(path.join(dir!, "manifest.json"), "utf8")));
    } catch {
      return null;
    }
  }

  app.get("/v1/models/hviske", async (c) => {
    const refused = await gate(c.get("accountId"));
    if (refused) return c.json(refused.body, refused.status);
    const manifest = await loadManifest();
    if (!manifest) {
      log("error", "model_manifest_invalid", { dir });
      return c.json({ error: "The model is not ready on the server.", code: "unavailable" }, 503);
    }
    return c.json(manifest, 200, { "Cache-Control": "private, no-store" });
  });

  app.get("/v1/models/hviske/files/:name", async (c) => {
    const refused = await gate(c.get("accountId"));
    if (refused) return c.json(refused.body, refused.status);
    const manifest = await loadManifest();
    if (!manifest) return c.json({ error: "The model is not ready on the server.", code: "unavailable" }, 503);

    // Only a name the manifest lists is ever opened, so a request cannot reach anything else in the folder.
    const entry = manifest.files.find((f) => f.name === c.req.param("name"));
    if (!entry) return c.json({ error: "No such file.", code: "not_found" }, 404);
    const file = path.join(dir!, entry.name);
    const size = (await stat(file).catch(() => null))?.size;
    if (size === undefined || size !== entry.bytes) {
      log("error", "model_file_wrong", { name: entry.name, want: entry.bytes, got: size ?? null });
      return c.json({ error: "The model is not ready on the server.", code: "unavailable" }, 503);
    }

    const range = parseRange(c.req.header("range"), size);
    if (range === null) return c.body(null, 416, { "Content-Range": `bytes */${size}` });
    const [start, end, status] = range === "none" ? [0, size - 1, 200 as const] : [range.start, range.end, 206 as const];
    const headers: Record<string, string> = {
      "Content-Type": "application/octet-stream",
      "Content-Length": String(end - start + 1),
      "Accept-Ranges": "bytes",
      "Cache-Control": "private, no-store",
    };
    if (status === 206) headers["Content-Range"] = `bytes ${start}-${end}/${size}`;
    log("info", "model_download", { name: entry.name, start, end, account: c.get("accountId") });
    const body = Readable.toWeb(createReadStream(file, { start, end })) as ReadableStream;
    return new Response(body, { status, headers });
  });
}
