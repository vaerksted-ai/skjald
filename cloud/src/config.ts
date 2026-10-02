import { z } from "zod";

const Env = z.object({
  PORT: z.coerce.number().default(8787),
  DATABASE_URL: z.string().min(1),
  OPENROUTER_API_KEY: z.string().min(1),
  OPENROUTER_BASE_URL: z.string().default("https://openrouter.ai/api/v1"),
  TRANSCRIBE_MODEL: z.string().default("openai/whisper-large-v3-turbo"),
  // Per-language routes, JSON: {"da": {"provider":"openai-compatible","baseUrl":"https://...","model":"...","apiKeyEnv":"DA_KEY","chunkSeconds":30}}.
  // See routes.ts. Unset: every language uses TRANSCRIBE_MODEL on OpenRouter.
  TRANSCRIBE_ROUTES: z.string().optional(),
  OUTCOME_MODEL: z.string().default("anthropic/claude-sonnet-4.5"),
  // "appId:key,appId2:key2". One key per app; the app id is stored on every job.
  API_KEYS: z.string().min(1),
  DATA_DIR: z.string().default("/tmp/skjald-cloud"),
  CHUNK_SECONDS: z.coerce.number().int().min(30).default(300),
  CHUNK_OVERLAP_SECONDS: z.coerce.number().min(0).default(2),
  // Whisper calls in flight per job. OpenRouter's upstream timeout is 60 s, so keep chunks short.
  TRANSCRIBE_CONCURRENCY: z.coerce.number().int().min(1).default(3),
  MAX_UPLOAD_BYTES: z.coerce.number().default(500 * 1024 * 1024),
  // Uploaded audio is deleted when transcription ends; results are kept this long for pickup.
  RESULT_TTL_HOURS: z.coerce.number().default(24),

  // --- contract v2: accounts, entitlement, quota (see docs/contract-v2.md) ---
  TRIAL_SECONDS: z.coerce.number().nonnegative().default(1800),
  PLAN_SECONDS_PER_PERIOD: z.coerce.number().positive().default(36000),
  DAILY_COST_LIMIT_USD: z.coerce.number().nonnegative().default(50),
  MAX_AUDIO_SECONDS: z.coerce.number().positive().default(14400),
  INSTALL_JOBS_PER_HOUR: z.coerce.number().int().positive().default(20),
  IP_INSTALLS_PER_DAY: z.coerce.number().int().positive().default(10),
  // Bitrate used to turn Content-Length into an audio-seconds estimate at submit (the client sends 32 kbps AAC).
  ESTIMATE_BITRATE_BPS: z.coerce.number().positive().default(32000),
  // true: take the client IP from the first X-Forwarded-For entry. Only behind a proxy that overwrites the header.
  TRUST_PROXY: z.enum(["true", "false"]).default("false"),
  // Mixed into the stored hash of a client IP (per-IP install limit). Set it in production.
  IP_HASH_SALT: z.string().default("skjald-cloud"),
  // Apple (StoreKit 2). Unset APPLE_ROOT_CERTS_DIR: PUT /v1/entitlements/apple answers 503.
  APPLE_ROOT_CERTS_DIR: z.string().optional(),
  APPLE_PRODUCT_IDS: z.string().default(""),
  APPLE_BUNDLE_ID: z.string().default("skjald.vaerksted.ai"),
  // Numeric App Store app id. Apple requires it to verify PRODUCTION transactions; without it only sandbox ones verify.
  // An empty string (docker compose passes `${APPLE_APP_ID:-}` through as "") means unset, not 0.
  APPLE_APP_ID: z.preprocess((v) => (v === "" ? undefined : v), z.coerce.number().int().optional()),
  APPLE_ALLOW_SANDBOX: z.enum(["true", "false"]).default("true"),
  // OCSP revocation checks against Apple. Needs outbound network; off by default.
  APPLE_ONLINE_CHECKS: z.enum(["true", "false"]).default("false"),
});

export type Config = z.infer<typeof Env>;

export function loadConfig(env: NodeJS.ProcessEnv = process.env): Config {
  return Env.parse(env);
}

export function parseApiKeys(raw: string): Map<string, string> {
  const keys = new Map<string, string>();
  for (const pair of raw.split(",")) {
    const i = pair.indexOf(":");
    if (i <= 0 || i === pair.length - 1) throw new Error("API_KEYS must be appId:key[,appId:key]");
    keys.set(pair.slice(i + 1).trim(), pair.slice(0, i).trim());
  }
  return keys;
}
