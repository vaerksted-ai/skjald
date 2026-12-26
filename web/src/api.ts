import type { JobResult, JobState, Me } from "./types";

/** An error from Skjald Cloud or the network. `message` is plain text a person can read. */
export class CloudError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly code: string | null = null,
    readonly retryAfter: number | null = null,
  ) {
    super(message);
    this.name = "CloudError";
  }
}

/** The words the Mac app's error screens look for (frontend/src/lib/cloudState.ts), so one classifier serves both. */
function messageFor(status: number, code: string | null, serverText: string | null, retryAfter: number | null): string {
  if (status === 401) return "Not signed in. Sign in again.";
  if (status === 402) {
    return code === "quota_exceeded"
      ? "Your words for this month are used up."
      : "Skjald Cloud needs a plan. Your free trial words are used up.";
  }
  if (status === 426) return "Update Skjald: this version is too old for Skjald Cloud.";
  if (status === 429) return `The service asked us to wait${retryAfter ? ` ${retryAfter} seconds` : " a little"} before trying again.`;
  if (status === 503) return code === "capacity" ? "Skjald Cloud is full for today. Try again tomorrow." : "Skjald Cloud is unavailable. Try again in a few minutes.";
  return serverText || `Skjald Cloud answered ${status}.`;
}

export interface ApiOptions {
  server: string;
  token?: string | null;
  fetchImpl?: typeof fetch;
  /** "web/<version>" is sent as X-Skjald-Client so the service can ask a stale tab to reload. */
  version?: string;
}

export class CloudApi {
  private fetchImpl: typeof fetch;
  constructor(private opts: ApiOptions) {
    // Bound: an unbound window.fetch throws "Illegal invocation" when called as a method.
    this.fetchImpl = opts.fetchImpl ?? ((input, init) => fetch(input, init));
  }

  private async call(method: string, path: string, init: { json?: unknown; form?: FormData; auth?: boolean; signal?: AbortSignal } = {}): Promise<Response> {
    const headers: Record<string, string> = { "X-Skjald-Client": `web/${this.opts.version ?? "0.1.0"}` };
    if (init.auth !== false && this.opts.token) headers.Authorization = `Bearer ${this.opts.token}`;
    let body: BodyInit | undefined;
    if (init.json !== undefined) {
      headers["Content-Type"] = "application/json";
      body = JSON.stringify(init.json);
    } else if (init.form) {
      body = init.form; // the browser adds the multipart boundary and Content-Length
    }
    let res: Response;
    try {
      res = await this.fetchImpl(`${this.opts.server}${path}`, { method, headers, body, signal: init.signal });
    } catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") throw e;
      throw new CloudError("Could not reach the server. Check the address in Settings and your connection.", 0);
    }
    if (res.ok) return res;
    let code: string | null = null;
    let text: string | null = null;
    try {
      const j = (await res.json()) as { code?: string; error?: string };
      code = j.code ?? null;
      text = j.error ?? null;
    } catch {
      // Not JSON (a proxy page): the status alone decides the message.
    }
    const retry = Number(res.headers.get("Retry-After"));
    const retryAfter = Number.isFinite(retry) && retry > 0 ? retry : null;
    throw new CloudError(messageFor(res.status, code, text, retryAfter), res.status, code, retryAfter);
  }

  /** Always succeeds from the caller's side: the service never says whether the address exists. */
  async emailStart(email: string): Promise<void> {
    await this.call("POST", "/v1/auth/email/start", { json: { email }, auth: false });
  }

  async emailVerify(email: string, code: string): Promise<{ token: string; account: { id: string; email: string | null } }> {
    const res = await this.call("POST", "/v1/auth/email/verify", {
      json: { email, code, platform: "windows", appVersion: this.opts.version ?? "0.1.0", deviceName: "Web browser" },
      auth: false,
    });
    return (await res.json()) as { token: string; account: { id: string; email: string | null } };
  }

  async logout(): Promise<void> {
    await this.call("POST", "/v1/auth/logout");
  }

  async me(): Promise<Me> {
    return (await (await this.call("GET", "/v1/me")).json()) as Me;
  }

  /** The metadata field must come first, then the audio (contract-v2.md). */
  async submit(audio: Blob, fileName: string, meta: { language: string; summaryLanguage?: string; vocabulary?: string[] }, signal?: AbortSignal): Promise<string> {
    const form = new FormData();
    // Cloud only validates source against its device list today and does not use it, so the web app sends "mac" rather than needing a new Cloud value.
    form.append("metadata", JSON.stringify({ language: meta.language, vocabulary: meta.vocabulary ?? [], markersMs: [], source: "mac", summaryLanguage: meta.summaryLanguage, diarize: true }));
    form.append("audio", audio, fileName);
    const res = await this.call("POST", "/v1/jobs", { form, signal });
    return ((await res.json()) as { jobId: string }).jobId;
  }

  async status(id: string, signal?: AbortSignal): Promise<{ status: JobState; transcribedUntil: number }> {
    return (await (await this.call("GET", `/v1/jobs/${id}`, { signal })).json()) as { status: JobState; transcribedUntil: number };
  }

  async result(id: string): Promise<JobResult> {
    return (await (await this.call("GET", `/v1/jobs/${id}/result`)).json()) as JobResult;
  }

  /** Cancels a running job, or deletes the content of a finished one. */
  async remove(id: string): Promise<void> {
    await this.call("DELETE", `/v1/jobs/${id}`);
  }
}

const sleep = (ms: number, signal?: AbortSignal) =>
  new Promise<void>((resolve, reject) => {
    if (signal?.aborted) return reject(new DOMException("Aborted", "AbortError"));
    const t = setTimeout(resolve, ms);
    signal?.addEventListener("abort", () => {
      clearTimeout(t);
      reject(new DOMException("Aborted", "AbortError"));
    });
  });

/** Waits for a job to finish and returns its result. `onProgress` hears each poll. Throws on failed or cancelled. */
export async function waitForResult(
  api: Pick<CloudApi, "status" | "result">,
  id: string,
  onProgress: (p: { status: JobState; transcribedUntil: number }) => void,
  signal?: AbortSignal,
  intervalMs = 2000,
): Promise<JobResult> {
  for (;;) {
    const p = await api.status(id, signal);
    onProgress(p);
    if (p.status === "done") return api.result(id);
    if (p.status === "failed") {
      // The result route says why ("Failed: quota_exceeded"); a 409 carries it in the message.
      try {
        await api.result(id);
      } catch (e) {
        throw e instanceof CloudError ? new CloudError(e.message.replace(/^Failed: /, "Could not process the recording: "), e.status, e.code) : e;
      }
      throw new CloudError("Could not process the recording.", 409);
    }
    if (p.status === "cancelled") throw new DOMException("Cancelled", "AbortError");
    await sleep(intervalMs, signal);
  }
}
