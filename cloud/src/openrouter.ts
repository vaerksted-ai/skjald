import { readFile } from "node:fs/promises";
import type { Config } from "./config.js";
import { normalizeLanguage } from "./languages.js";
import { Routes, type ResolvedRoute } from "./routes.js";
import type { ResultLine } from "./types.js";
import { recordUpstream } from "./metrics.js";
import pLimit from "./limit.js";

const opOf = (path: string) => (path.includes("transcriptions") ? "transcribe" : "chat");
const upstreamHost = (baseUrl: string) => {
  try {
    return new URL(baseUrl).host;
  } catch {
    return "unknown";
  }
};

export interface TranscribeResult {
  lines: ResultLine[]; // times relative to the chunk
  costUsd: number;
  /** ISO 639-1 as the provider detected it, when it said. */
  language: string | null;
}

/** What the OpenAI-compatible transcription endpoint returns for verbose_json. */
interface VerboseJson {
  text?: string;
  language?: string;
  duration?: number;
  segments?: Array<{ start: number; end: number; text: string }>;
  usage?: { cost?: number; seconds?: number };
}

/** What Azure Speech fast transcription returns (api-version 2025-10-15). Times are milliseconds. */
interface AzureTranscribeResult {
  durationMilliseconds?: number;
  combinedPhrases?: Array<{ text?: string }>;
  phrases?: Array<{ offsetMilliseconds?: number; durationMilliseconds?: number; text?: string; locale?: string }>;
}

export const AZURE_SPEECH_API_VERSION = "2025-10-15";
const AZURE_MAX_PHRASES = 200; // the MAI-Transcribe-2 limit; 2.5 takes more

export function linesFromAzure(body: AzureTranscribeResult, chunkSeconds: number): ResultLine[] {
  const timed = (body.phrases ?? []).filter((p) => (p.text ?? "").trim());
  if (timed.length) {
    return timed.map((p) => {
      const start = (p.offsetMilliseconds ?? 0) / 1000;
      return { start, end: start + (p.durationMilliseconds ?? 0) / 1000, speaker: null, text: p.text!.trim() };
    });
  }
  const text = (body.combinedPhrases ?? []).map((c) => c.text ?? "").join(" ").trim();
  return text ? [{ start: 0, end: (body.durationMilliseconds ?? chunkSeconds * 1000) / 1000, speaker: null, text }] : [];
}

export function linesFromResponse(body: VerboseJson, chunkSeconds: number): ResultLine[] {
  if (body.segments?.length) {
    return body.segments
      .filter((s) => s.text.trim())
      .map((s) => ({ start: s.start, end: s.end, speaker: null, text: s.text.trim() }));
  }
  // Models with no timestamps (hviske) or text-only providers: one line spanning the chunk.
  // Timing is coarse but honest, and chunk joins are still de-duplicated by words.
  const text = (body.text ?? "").trim();
  return text ? [{ start: 0, end: body.duration ?? chunkSeconds, speaker: null, text }] : [];
}

/**
 * What we tell OpenRouter about where a write-up call may go: only providers with zero data retention, none that may train on
 * or log the prompt, no fallback to another provider, and only the providers we listed. Without this OpenRouter picks any
 * provider, including ones that keep prompts. If no endpoint matches, OpenRouter fails the call (it never relaxes these).
 */
export function chatProviderPrefs(cfg: Pick<Config, "OPENROUTER_CHAT_PROVIDERS">) {
  const only = cfg.OPENROUTER_CHAT_PROVIDERS.split(",").map((p) => p.trim()).filter(Boolean);
  return { zdr: true, data_collection: "deny" as const, allow_fallbacks: false, ...(only.length ? { only } : {}) };
}

export class OpenRouter {
  readonly routes: Routes;
  /** One cap on provider calls for this whole instance, shared by every job (OPENROUTER_CONCURRENCY). */
  private readonly gate: ReturnType<typeof pLimit>;

  constructor(private cfg: Config, private fetchImpl: typeof fetch = fetch, private env: NodeJS.ProcessEnv = process.env) {
    this.routes = new Routes(cfg, env);
    this.gate = pLimit(cfg.OPENROUTER_CONCURRENCY ?? 6);
    if (cfg.OUTCOME_BEDROCK_MODEL_ID && !cfg.BEDROCK_API_KEY) throw new Error("OUTCOME_BEDROCK_MODEL_ID is set but BEDROCK_API_KEY is not");
  }

  /** `chunkSeconds` is this chunk's real length: the last one is shorter than the rest. */
  async transcribe(route: ResolvedRoute, file: string, chunkSeconds: number, language: string | null, vocabulary: string[], signal?: AbortSignal): Promise<TranscribeResult> {
    if (route.provider === "azure-speech") return this.transcribeAzure(route, file, chunkSeconds, language, vocabulary, signal);
    const { baseUrl, key } =
      route.provider === "openrouter"
        ? { baseUrl: this.cfg.OPENROUTER_BASE_URL, key: this.cfg.OPENROUTER_API_KEY }
        : { baseUrl: route.baseUrl!, key: route.apiKeyEnv ? this.env[route.apiKeyEnv]! : "" };
    const form = new FormData();
    form.set("file", new Blob([await readFile(file)], { type: "audio/mpeg" }), "chunk.mp3");
    form.set("model", route.model);
    form.set("response_format", "verbose_json");
    if (language) form.set("language", language);
    if (vocabulary.length) form.set("prompt", vocabulary.join(", ").slice(0, 600));
    const body = await this.post<VerboseJson>(baseUrl, key, "/audio/transcriptions", form, {}, signal);
    const cost = body.usage?.cost ?? ((route.costPerHourUsd ?? 0) * chunkSeconds) / 3600;
    return { lines: linesFromResponse(body, chunkSeconds), costUsd: cost, language: normalizeLanguage(body.language) };
  }

  /**
   * MAI-Transcribe through Azure Speech fast transcription. The resource (and so the processing) is in the region the
   * route's baseUrl points at: create it in westeurope, northeurope or swedencentral. Azure does not report a cost, so set
   * costPerHourUsd on the route. Auth is a subscription key header, not a bearer token.
   */
  private async transcribeAzure(route: ResolvedRoute, file: string, chunkSeconds: number, language: string | null, vocabulary: string[], signal?: AbortSignal): Promise<TranscribeResult> {
    const key = this.env[route.apiKeyEnv!]!;
    const definition = {
      ...(language ? { locales: [language] } : {}),
      enhancedMode: { enabled: true, model: route.model, modelOptions: { timestamps: "segment", transcribeStyle: "clean" } },
      ...(vocabulary.length ? { phraseList: { phrases: vocabulary.slice(0, AZURE_MAX_PHRASES) } } : {}),
    };
    const form = new FormData();
    form.set("audio", new Blob([await readFile(file)], { type: "audio/mpeg" }), "chunk.mp3");
    form.set("definition", JSON.stringify(definition));
    const body = await this.post<AzureTranscribeResult>(
      route.baseUrl!,
      "",
      `/speechtotext/transcriptions:transcribe?api-version=${AZURE_SPEECH_API_VERSION}`,
      form,
      { "Ocp-Apim-Subscription-Key": key },
      signal,
    );
    const detected = body.phrases?.find((p) => p.locale)?.locale;
    return { lines: linesFromAzure(body, chunkSeconds), costUsd: ((route.costPerHourUsd ?? 0) * chunkSeconds) / 3600, language: normalizeLanguage(detected) };
  }

  async chat(system: string, user: string, model?: string, signal?: AbortSignal): Promise<{ text: string; costUsd: number }> {
    if (this.cfg.OUTCOME_BEDROCK_MODEL_ID) return this.chatBedrock(system, user, signal);
    const body = await this.post<{ choices: Array<{ message: { content: string } }>; usage?: { cost?: number } }>(
      this.cfg.OPENROUTER_BASE_URL,
      this.cfg.OPENROUTER_API_KEY,
      "/chat/completions",
      JSON.stringify({
        model: model ?? this.cfg.OUTCOME_MODEL,
        response_format: { type: "json_object" },
        provider: chatProviderPrefs(this.cfg),
        messages: [
          { role: "system", content: system },
          { role: "user", content: user },
        ],
      }),
      { "Content-Type": "application/json" },
      signal,
    );
    return { text: body.choices[0]?.message.content ?? "", costUsd: body.usage?.cost ?? 0 };
  }

  /**
   * The write-up through AWS Bedrock (Converse API) with an EU inference profile: the request stays inside the EU, and the provider
   * of the model sees nothing. No fallback to OpenRouter: if Bedrock fails, the job fails. Auth is a Bedrock API key as bearer token.
   * Converse has no JSON mode; the system prompt asks for JSON only and parseOutcome tolerates a fence.
   */
  private async chatBedrock(system: string, user: string, signal?: AbortSignal): Promise<{ text: string; costUsd: number }> {
    const body = await this.post<{ output?: { message?: { content?: Array<{ text?: string }> } }; usage?: { inputTokens?: number; outputTokens?: number } }>(
      `https://bedrock-runtime.${this.cfg.BEDROCK_REGION}.amazonaws.com`,
      this.cfg.BEDROCK_API_KEY!,
      `/model/${encodeURIComponent(this.cfg.OUTCOME_BEDROCK_MODEL_ID!)}/converse`,
      JSON.stringify({
        system: [{ text: system }],
        messages: [{ role: "user", content: [{ text: user }] }],
        inferenceConfig: { maxTokens: 4096, temperature: 0 },
      }),
      { "Content-Type": "application/json" },
      signal,
    );
    const text = (body.output?.message?.content ?? []).map((c) => c.text ?? "").join("");
    const costUsd = ((body.usage?.inputTokens ?? 0) * this.cfg.BEDROCK_PRICE_IN_PER_MTOK_USD + (body.usage?.outputTokens ?? 0) * this.cfg.BEDROCK_PRICE_OUT_PER_MTOK_USD) / 1e6;
    return { text, costUsd };
  }

  /** Retries 429 and 5xx twice with backoff; the upstream is a shared gateway. */
  private post<T>(baseUrl: string, key: string, path: string, body: BodyInit, headers: Record<string, string> = {}, signal?: AbortSignal): Promise<T> {
    // The gate is held per request including its retries, so a retrying call cannot be overtaken into more than N in flight.
    return this.gate(() => this.postOnce<T>(baseUrl, key, path, body, headers, signal));
  }

  private async postOnce<T>(baseUrl: string, key: string, path: string, body: BodyInit, headers: Record<string, string>, signal?: AbortSignal): Promise<T> {
    let lastError = "";
    for (let attempt = 0; attempt < 3; attempt++) {
      signal?.throwIfAborted(); // a cancelled job must not start (or retry) a call
      const t0 = process.hrtime.bigint();
      const seconds = () => Number(process.hrtime.bigint() - t0) / 1e9;
      let res: Response;
      try {
        res = await this.fetchImpl(baseUrl.replace(/\/$/, "") + path, {
          method: "POST",
          headers: { ...(key ? { Authorization: `Bearer ${key}` } : {}), ...headers },
          body,
          signal: signal ? AbortSignal.any([signal, AbortSignal.timeout(90_000)]) : AbortSignal.timeout(90_000),
        });
      } catch (e) {
        if (signal?.aborted) throw signal.reason ?? e; // cancelled by us: not an upstream failure
        recordUpstream(upstreamHost(baseUrl), opOf(path), (e as Error).name === "TimeoutError" ? "timeout" : "network_error", seconds());
        throw e;
      }
      recordUpstream(upstreamHost(baseUrl), opOf(path), res.status, seconds());
      if (res.ok) return (await res.json()) as T;
      lastError = `${res.status} ${(await res.text()).slice(0, 300)}`;
      if (res.status !== 429 && res.status < 500) break;
      await new Promise((r) => setTimeout(r, 1000 * 2 ** attempt));
      signal?.throwIfAborted();
    }
    throw new Error(`${path}: ${lastError}`);
  }
}
