import { describe, expect, it } from "vitest";
import { CloudApi, CloudError, waitForResult } from "../src/api";
import { classifyCloudError } from "@frontend/lib/cloudState";
import { normalizeServer, hostedServer, saveServer, savedServer } from "../src/config";
import { extensionFor, pickMime } from "../src/recorder";

interface Call { url: string; init: RequestInit }
function fake(replies: Array<Response | Error>) {
  const calls: Call[] = [];
  const f = (async (url: string | URL | Request, init?: RequestInit) => {
    calls.push({ url: String(url), init: init ?? {} });
    const r = replies.shift()!;
    if (r instanceof Error) throw r;
    return r;
  }) as typeof fetch;
  return { f, calls };
}
const json = (body: unknown, status = 200, headers: Record<string, string> = {}) => Response.json(body, { status, headers });

describe("CloudApi", () => {
  it("sends the metadata first, then the audio, with the token and the client header", async () => {
    const { f, calls } = fake([json({ jobId: "j1" }, 202)]);
    const api = new CloudApi({ server: "https://c.test", token: "tok", fetchImpl: f, version: "9.9.9" });
    const id = await api.submit(new Blob(["x"], { type: "audio/webm" }), "recording.webm", { language: "da", summaryLanguage: "Danish" });
    expect(id).toBe("j1");
    const { url, init } = calls[0]!;
    expect(url).toBe("https://c.test/v1/jobs");
    const headers = init.headers as Record<string, string>;
    expect(headers.Authorization).toBe("Bearer tok");
    expect(headers["X-Skjald-Client"]).toBe("web/9.9.9");
    const form = init.body as FormData;
    expect([...form.keys()]).toEqual(["metadata", "audio"]);
    expect(JSON.parse(String(form.get("metadata")))).toMatchObject({ language: "da", summaryLanguage: "Danish", source: "mac", diarize: true });
    expect((form.get("audio") as File).name).toBe("recording.webm");
  });

  it("does not send a token to the sign-in routes", async () => {
    const { f, calls } = fake([json({ token: "t", account: { id: "a", email: "x@y.dk" } })]);
    await new CloudApi({ server: "https://c.test", token: "old", fetchImpl: f }).emailVerify("x@y.dk", "123456");
    expect((calls[0]!.init.headers as Record<string, string>).Authorization).toBeUndefined();
    expect(JSON.parse(String(calls[0]!.init.body))).toMatchObject({ email: "x@y.dk", code: "123456", platform: "windows" });
  });

  it.each([
    [401, {}, "sign_in_required"],
    [402, { code: "no_plan" }, "no_plan"],
    [402, { code: "quota_exceeded" }, "quota"],
    [503, { code: "capacity" }, "capacity"],
    [426, { code: "upgrade_required" }, "upgrade_required"],
  ])("turns a %s answer into text the Mac app's classifier knows (%s)", async (status, body, kind) => {
    const { f } = fake([json({ error: "x", ...body }, status)]);
    const err = await new CloudApi({ server: "https://c.test", fetchImpl: f }).me().catch((e) => e);
    expect(err).toBeInstanceOf(CloudError);
    expect(classifyCloudError(err.message)).toBe(kind);
  });

  it("reads Retry-After on 429", async () => {
    const { f } = fake([json({ error: "slow" }, 429, { "Retry-After": "30" })]);
    const err = (await new CloudApi({ server: "https://c.test", fetchImpl: f }).me().catch((e) => e)) as CloudError;
    expect(err.retryAfter).toBe(30);
    expect(classifyCloudError(err.message)).toBe("rate_limited");
  });

  it("says the server could not be reached when the network fails", async () => {
    const { f } = fake([new TypeError("Failed to fetch")]);
    const err = (await new CloudApi({ server: "https://c.test", fetchImpl: f }).me().catch((e) => e)) as CloudError;
    expect(err.status).toBe(0);
    expect(classifyCloudError(err.message)).toBe("offline");
  });
});

describe("waitForResult", () => {
  const result = { transcript: [], outcome: { summary: "", decisions: [], actions: [] } };
  it("polls until done, then returns the result", async () => {
    const seen: string[] = [];
    const states = ["queued", "transcribing", "writing", "done"];
    const api = { status: async () => ({ status: states.shift() as never, transcribedUntil: 0 }), result: async () => result };
    expect(await waitForResult(api, "j", (p) => seen.push(p.status), undefined, 1)).toBe(result);
    expect(seen).toEqual(["queued", "transcribing", "writing", "done"]);
  });
  it("says why a job failed", async () => {
    const api = { status: async () => ({ status: "failed" as const, transcribedUntil: 0 }), result: async () => { throw new CloudError("Failed: quota_exceeded", 409); } };
    await expect(waitForResult(api, "j", () => undefined, undefined, 1)).rejects.toThrow("Could not process the recording: quota_exceeded");
  });
  it("stops when asked", async () => {
    const ctl = new AbortController();
    const api = { status: async () => ({ status: "queued" as const, transcribedUntil: 0 }), result: async () => result };
    const p = waitForResult(api, "j", () => ctl.abort(), ctl.signal, 5);
    await expect(p).rejects.toMatchObject({ name: "AbortError" });
  });
});

describe("server address setting", () => {
  it("normalises what a person types", () => {
    expect(normalizeServer("cloud.example.com")).toBe("https://cloud.example.com");
    expect(normalizeServer(" https://cloud.example.com/ ")).toBe("https://cloud.example.com");
    expect(normalizeServer("http://localhost:8787")).toBe("http://localhost:8787");
    expect(normalizeServer("https://x.dk/api/")).toBe("https://x.dk/api");
    expect(normalizeServer("ftp://x.dk")).toBeNull();
    expect(normalizeServer("")).toBeNull();
  });
  it("keeps the saved address in storage and forgets it", () => {
    const mem = new Map<string, string>();
    const storage = { getItem: (k: string) => mem.get(k) ?? null, setItem: (k: string, v: string) => void mem.set(k, v), removeItem: (k: string) => void mem.delete(k) };
    saveServer("https://a.test", storage);
    expect(savedServer(storage)).toBe("https://a.test");
    saveServer(null, storage);
    expect(savedServer(storage)).toBeNull();
  });
  it("reads the hosted address from /config.json", async () => {
    const f = (async () => json({ server: "https://hosted.test/" })) as unknown as typeof fetch;
    expect(await hostedServer(f)).toBe("https://hosted.test");
  });
  it("is empty when nothing is set, so the app asks", async () => {
    const f = (async () => new Response("<html>", { status: 200 })) as unknown as typeof fetch;
    expect(await hostedServer(f)).toBeNull();
  });
});

describe("recorder formats", () => {
  it("prefers webm with Opus, which Edge and Chrome write", () => {
    expect(pickMime(() => true)).toBe("audio/webm;codecs=opus");
    expect(pickMime((t) => t === "audio/mp4")).toBe("audio/mp4");
    expect(pickMime(() => false)).toBeNull();
  });
  it("names the file for its format", () => {
    expect(extensionFor("audio/webm;codecs=opus")).toBe("webm");
    expect(extensionFor("audio/mp4")).toBe("m4a");
  });
});
