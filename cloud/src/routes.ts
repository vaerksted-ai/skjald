import { z } from "zod";
import type { Config } from "./config.js";

/**
 * Which model transcribes (and writes the outcome for) which language. Keys of the route table
 * are ISO 639-1 codes plus "default". A route is OpenRouter, any OpenAI-compatible speech-to-text
 * server (`openai-compatible`: a self-hosted worker behind /audio/transcriptions), or Azure Speech
 * fast transcription (`azure-speech`: MAI-Transcribe in a resource we create in an EU region, so the
 * audio is processed there and nowhere else).
 */
export const Route = z
  .object({
    provider: z.enum(["openrouter", "openai-compatible", "azure-speech"]).default("openrouter"),
    model: z.string().min(1),
    /** Required for openai-compatible and azure-speech (for Azure: https://<resource>.cognitiveservices.azure.com, a resource created in an EU region). */
    baseUrl: z.string().url().optional(),
    /** Name of the environment variable holding this route's key, so keys never sit in the table. */
    apiKeyEnv: z.string().optional(),
    /** Some models cannot take long audio (hviske: ~35 s). */
    chunkSeconds: z.number().int().min(10).optional(),
    overlapSeconds: z.number().min(0).optional(),
    /** For providers that do not report usage.cost: USD per hour of audio. */
    costPerHourUsd: z.number().nonnegative().optional(),
    /** Overrides OUTCOME_MODEL for meetings in this language. */
    outcomeModel: z.string().optional(),
  })
  .refine((r) => r.provider === "openrouter" || !!r.baseUrl, { message: "openai-compatible and azure-speech routes need baseUrl" })
  .refine((r) => r.provider !== "azure-speech" || !!r.apiKeyEnv, { message: "azure-speech routes need apiKeyEnv" });
export type Route = z.infer<typeof Route>;

export interface ResolvedRoute extends Route {
  /** The language key this route was picked for ("default" when none matched). */
  key: string;
  chunkSeconds: number;
  overlapSeconds: number;
}

export class Routes {
  private table: Record<string, Route>;

  constructor(private cfg: Config, env: NodeJS.ProcessEnv = process.env) {
    const parsed = cfg.TRANSCRIBE_ROUTES ? z.record(z.string(), Route).parse(JSON.parse(cfg.TRANSCRIBE_ROUTES)) : {};
    this.table = { default: { provider: "openrouter", model: cfg.TRANSCRIBE_MODEL }, ...parsed };
    for (const [k, r] of Object.entries(this.table)) {
      if (r.apiKeyEnv && !env[r.apiKeyEnv]) throw new Error(`Route "${k}" names ${r.apiKeyEnv}, which is not set`);
    }
  }

  /** Provider of every route in the table, the default included. */
  providers(): string[] {
    return Object.values(this.table).map((r) => r.provider);
  }

  /** True when any language has its own route, i.e. detecting the language is worth a call. */
  get hasLanguageRoutes(): boolean {
    return Object.keys(this.table).some((k) => k !== "default");
  }

  pick(language: string | null): ResolvedRoute {
    const key = language && this.table[language] ? language : "default";
    const r = this.table[key]!;
    return { ...r, key, chunkSeconds: r.chunkSeconds ?? this.cfg.CHUNK_SECONDS, overlapSeconds: r.overlapSeconds ?? this.cfg.CHUNK_OVERLAP_SECONDS };
  }
}
