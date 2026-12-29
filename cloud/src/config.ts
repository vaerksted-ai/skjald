import { z } from "zod";

const Env = z.object({
  PORT: z.coerce.number().default(8787),
  DATABASE_URL: z.string().min(1),
  OPENROUTER_API_KEY: z.string().min(1),
  OPENROUTER_BASE_URL: z.string().default("https://openrouter.ai/api/v1"),
  TRANSCRIBE_MODEL: z.string().default("openai/whisper-large-v3-turbo"),
  // Per-language routes, JSON (provider: openrouter, openai-compatible or azure-speech): {"da": {"provider":"openai-compatible","baseUrl":"https://...","model":"...","apiKeyEnv":"DA_KEY","chunkSeconds":30}}.
  // See routes.ts. Unset: every language uses TRANSCRIBE_MODEL on OpenRouter.
  TRANSCRIBE_ROUTES: z.string().optional(),
  OUTCOME_MODEL: z.string().default("anthropic/claude-sonnet-4.5"),
  // OpenRouter provider slugs the write-up (chat) call may be routed to, comma separated. Sent as provider.only together with
  // zdr, data_collection "deny" and allow_fallbacks false (openrouter.ts). OpenRouter answers an error when the model has no
  // zero-retention endpoint at one of these providers: that is the intended failure, never a silent fallback. Empty: no list.
  OPENROUTER_CHAT_PROVIDERS: z.string().default("anthropic,google-vertex,amazon-bedrock"),
  // EU only write-up: when OUTCOME_BEDROCK_MODEL_ID is set, the write-up (chat) call goes to AWS Bedrock (Converse API) in BEDROCK_REGION
  // instead of OpenRouter. Unset (default): OpenRouter, as above. The id must be an EU inference profile (eu.anthropic.claude-sonnet-5-5 style):
  // the global. profile routes worldwide and is refused. Needs BEDROCK_API_KEY (a Bedrock API key whose IAM policy allows invoking that one
  // profile). Bedrock reports no cost, so set the two prices (USD per million tokens) or the ledger records 0. The per-language outcomeModel
  // of a route is an OpenRouter model name and is ignored while this is on.
  OUTCOME_BEDROCK_MODEL_ID: z.preprocess((v) => (v === "" ? undefined : v), z.string().regex(/^eu\./, "must be an EU inference profile id starting with eu.").optional()),
  BEDROCK_REGION: z.string().regex(/^eu-/, "must be an EU region, for example eu-central-1").default("eu-central-1"),
  BEDROCK_API_KEY: z.preprocess((v) => (v === "" ? undefined : v), z.string().optional()),
  BEDROCK_PRICE_IN_PER_MTOK_USD: z.coerce.number().nonnegative().default(0),
  BEDROCK_PRICE_OUT_PER_MTOK_USD: z.coerce.number().nonnegative().default(0),
  // Browser origins allowed to call the API, comma separated, exact scheme://host[:port] (no "*"). Unset: no CORS headers, nothing changes.
  // Set it to the address of the web app, for example "https://app.example.com". See middleware/cors.ts.
  CORS_ALLOWED_ORIGINS: z.string().default(""),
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
  // Usage is counted in WORDS (contract v3). TRIAL_WORDS unset: the `trial` row of the tiers table (27,000 words, 3 hours), for accounts signed in with Apple only. Internal testers: TRIAL_WORDS=1000000.
  TRIAL_WORDS: z.preprocess((v) => (v === "" ? undefined : v), z.coerce.number().int().nonnegative().optional()),
  // Reservation at submit: audio minutes x this = estimated words.
  WORDS_PER_AUDIO_MINUTE: z.coerce.number().positive().default(150),
  // JSON {"productId":"personal",...}: which tier an Apple product buys. A product not listed is refused.
  APPLE_PRODUCT_TIERS: z.preprocess((v) => (v === "" ? undefined : v), z.string().default("{}")), // "" (compose passes unset vars through) means none
  DAILY_COST_LIMIT_USD: z.coerce.number().nonnegative().default(50),
  MAX_AUDIO_SECONDS: z.coerce.number().positive().default(14400),
  INSTALL_JOBS_PER_HOUR: z.coerce.number().int().positive().default(20),
  IP_INSTALLS_PER_DAY: z.coerce.number().int().positive().default(10),
  // Bitrate used to turn Content-Length into an audio-seconds estimate at submit (the client sends 32 kbps AAC).
  ESTIMATE_BITRATE_BPS: z.coerce.number().positive().default(32000),
  // true: take the client IP from the first X-Forwarded-For entry. Only behind a proxy that overwrites the header.
  TRUST_PROXY: z.enum(["true", "false"]).default("false"),
  // Mixed into the stored hash of a client IP (per-IP install limit). Set it in production.
  // Comma-separated email domains whose accounts are on the Enterprise tier: no store subscription, billed outside the app.
  ENTERPRISE_EMAIL_DOMAINS: z.string().default("meshfirm.com"),
  IP_HASH_SALT: z.string().default("skjald-cloud"), // DEFAULT_IP_HASH_SALT; loadConfig refuses it in production
  // 1: let NODE_ENV=production start with processing that is not EU pinned (see assertProductionSafe). A logged, explicit opt-out; leave unset.
  ALLOW_NON_EU_PROCESSING: z.enum(["0", "1"]).default("0"),
  // Stripe, the way a Mac (or any non-App-Store) install buys a plan. Unset STRIPE_SECRET_KEY: the checkout and portal
  // routes answer 503. The webhook needs STRIPE_WEBHOOK_SECRET (the endpoint's signing secret, whsec_...).
  STRIPE_SECRET_KEY: z.string().optional(),
  STRIPE_WEBHOOK_SECRET: z.string().optional(),
  // JSON {"<price lookup key>":"<tier id>"}: which tier a Stripe price buys. A price not listed is not ours (the Stripe
  // account also sells other products and sends us their events): it is ignored.
  STRIPE_PRICE_TIERS: z.preprocess((v) => (v === "" ? undefined : v), z.string().default('{"skjald_cloud_personal_monthly":"personal","skjald_cloud_business_monthly":"business","skjald_cloud_29_monthly":"cloud29","skjald_cloud_39_monthly":"cloud39","skjald_cloud_59_monthly":"cloud59","skjald_cloud_79_monthly":"cloud79","skjald_cloud_149_monthly":"cloudunlimited"}')),
  // The lookup key of the one-time Stripe price of ONE extra Cloud hour (a top-up). The price itself, tax behaviour included, lives in Stripe.
  STRIPE_TOPUP_LOOKUP_KEY: z.string().default("skjald_cloud_topup_hour"),
  // The switch for card billing. Unset, empty or "false" is off: checkout and top-up answer 503, and the webhook checks the signature, logs
  // and answers 200 without writing anything (not even to stripe_events, so those events can be replayed once it is on). Turn it on only
  // after the terms URL is set in the Stripe Dashboard and the card test purchase has passed (a person's call).
  STRIPE_BILLING_LIVE: z.preprocess((v) => (v === "" ? undefined : v), z.enum(["true", "false"]).default("false")),
  // The page the consent box at checkout links to. Stripe also needs the same URL under Dashboard > Settings > Public details (terms of service).
  STRIPE_TERMS_URL: z.string().default("https://skjald.app/terms"),
  // Where Stripe sends the person after paying, or backing out. The app notices by asking /v1/me.
  STRIPE_SUCCESS_URL: z.string().default("https://skjald.app/thanks.html"),
  STRIPE_CANCEL_URL: z.string().default("https://skjald.app/thanks.html?cancelled=1"),
  // Apple (StoreKit 2). Unset APPLE_ROOT_CERTS_DIR: PUT /v1/entitlements/apple answers 503.
  APPLE_ROOT_CERTS_DIR: z.string().optional(),
  APPLE_BUNDLE_ID: z.string().default("skjald.vaerksted.ai"),
  // The App Store consumable that sells one top-up pack (10 hours, 70 kr). Must be the product id created in App Store Connect.
  APPLE_TOPUP_PRODUCT_ID: z.string().default("3008"),
  // Numeric App Store app id. Apple requires it to verify PRODUCTION transactions; without it only sandbox ones verify.
  // An empty string (docker compose passes `${APPLE_APP_ID:-}` through as "") means unset, not 0.
  APPLE_APP_ID: z.preprocess((v) => (v === "" ? undefined : v), z.coerce.number().int().optional()),
  APPLE_ALLOW_SANDBOX: z.enum(["true", "false"]).default("true"),
  // OCSP revocation checks against Apple. Needs outbound network; off by default.
  APPLE_ONLINE_CHECKS: z.enum(["true", "false"]).default("false"),

  // --- contract v3: accounts and sessions ---
  NODE_ENV: z.string().default("development"),
  // 1: POST /v1/auth/dev signs anyone in by email, no code. For local testing only; refused when NODE_ENV=production.
  DEV_LOGIN: z.enum(["0", "1"]).default("0"),
  // Comma-separated testers' emails. With DEV_LOGIN=1, developer sign-in and the printing of email codes to the log are open to anyone
  // only when NODE_ENV=development (a developer's own machine). On any other non-production host (a staging server on the internet)
  // they work ONLY for the addresses listed here, so the host cannot be left open to the world by accident.
  DEV_LOGIN_EMAILS: z.string().default(""),
  SESSION_DAYS: z.coerce.number().positive().default(90),
  EMAIL_CODE_TTL_SECONDS: z.coerce.number().int().positive().default(600),
  EMAIL_CODE_MAX_ATTEMPTS: z.coerce.number().int().positive().default(5),
  EMAIL_STARTS_PER_ADDRESS_HOUR: z.coerce.number().int().positive().default(5),
  EMAIL_STARTS_PER_IP_HOUR: z.coerce.number().int().positive().default(20),
  EMAIL_VERIFIES_PER_IP_HOUR: z.coerce.number().int().positive().default(60),
  // Resend (https://resend.com). Unset: codes are not sent (dev: printed to the log when DEV_LOGIN=1).
  RESEND_API_KEY: z.string().optional(),
  MAIL_FROM: z.string().default("Skjald <skjald@skjald.app>"),

  // --- contract v3: outcomes without audio, push (APNs) ---
  OUTCOME_REWRITES_PER_DAY: z.coerce.number().int().positive().default(20),
  MAX_OUTCOME_WORDS: z.coerce.number().int().positive().default(60000),
  // APNs token auth. Unset APNS_KEY_P8 (or key/team id): push is off and notifyJobFinished is a no-op.
  // APNS_KEY_P8 is the PEM text of the .p8 key (literal \n allowed) or a path to the file.
  APNS_KEY_P8: z.string().optional(),
  APNS_KEY_ID: z.string().optional(),
  APNS_TEAM_ID: z.string().optional(),
  APNS_TOPIC: z.string().default("skjald.vaerksted.ai"),

  // hviske, the Danish speech model, for design partners only (routes/models.ts). HVISKE_MODEL_DIR holds the model
  // files and their manifest.json (scripts/hviske-manifest.sh); unset, the routes answer 404. Only the accounts whose
  // email is listed (comma separated, case does not matter) can download it: its licence is CC BY-NC, cleared for
  // the design partners and nobody else.
  HVISKE_MODEL_DIR: z.string().optional(),
  HVISKE_ALLOWED_EMAILS: z.string().default(""),

  // LICENCE: design partners only. Danish transcription with hviske on OUR host (hviske.ts): dormant, off by default everywhere.
  // CC BY-NC weights, cleared by syv.ai for named design partners, NOT for general subscribers.
  // It needs all three: HVISKE_CLOUD_ENABLED=1, the account on HVISKE_CLOUD_ALLOWED_ACCOUNTS (ids or emails, comma separated;
  // empty means nobody; no wildcard) and HVISKE_WEIGHTS_DIR (a mounted folder; the service never downloads weights).
  HVISKE_CLOUD_ENABLED: z.enum(["0", "1"]).default("0"),
  HVISKE_CLOUD_ALLOWED_ACCOUNTS: z.string().default(""),
  HVISKE_WEIGHTS_DIR: z.string().optional(),
  HVISKE_WORKER_BIN: z.string().default("hviske-worker"),
  HVISKE_WORKERS: z.coerce.number().int().min(1).default(1),
  HVISKE_CHUNK_TIMEOUT_SECONDS: z.coerce.number().positive().default(120),

  // Revoking the Sign in with Apple grant when an account is deleted (App Store requirement). All four must be set; see docs/DEPLOY.md.
  // APPLE_SIGNIN_KEY_P8 is the PEM text of the Sign in with Apple .p8 key (literal \n allowed) or a path. The team id is APPLE_TEAM_ID.
  APPLE_SIGNIN_KEY_P8: z.string().optional(),
  APPLE_SIGNIN_KEY_ID: z.string().optional(),
  APPLE_TEAM_ID: z.string().optional(),
  // 32 bytes as 64 hex chars or base64 (`openssl rand -hex 32`). Encrypts the stored Apple refresh token (AES-256-GCM). Unset: none is stored.
  TOKEN_ENCRYPTION_KEY: z.string().optional(),
  // Sign in with Google: comma-separated OAuth client ids whose ID tokens are accepted (the Desktop app client and the iOS client).
  // Unset: POST /v1/auth/google answers 401 for everything.
  GOOGLE_CLIENT_IDS: z.string().default(""),
});

// Runtime (contract v3): concurrency, leases, retention, API versioning. Owner: S3. Read by worker.ts and middleware/clientVersion.ts.
const RuntimeEnv = z.object({
  WORKER_CONCURRENCY: z.coerce.number().int().min(1).default(3),
  // Provider calls in flight across ALL jobs of this instance (3 jobs x 3 chunks must not stampede the gateway).
  OPENROUTER_CONCURRENCY: z.coerce.number().int().min(1).default(6),
  // Names this process in jobs.locked_by. Unset: random per process. Set it to something stable per replica to keep ownership across restarts.
  INSTANCE_ID: z.string().min(1).max(100).optional(),
  LEASE_SECONDS: z.coerce.number().positive().default(60),
  ORPHAN_FAIL_AFTER_MINUTES: z.coerce.number().positive().default(30),
  LEDGER_RETENTION_MONTHS: z.coerce.number().int().positive().default(13),
  // How often an idle worker polls the queue, and how often the retention sweep runs.
  WORKER_POLL_MS: z.coerce.number().int().min(10).default(1500),
  SWEEP_INTERVAL_SECONDS: z.coerce.number().positive().default(60),
  // JSON {"ios":"0.4.2","macos":"0.4.2"}; a client below its platform's minimum gets 426 upgrade_required.
  MIN_CLIENT_VERSIONS: z.string().default("{}"),
  REQUIRE_CLIENT_HEADER: z.enum(["0", "1"]).default("0"),
});

// Sync (contract-v4-sync.md). Everything is OFF unless SYNC_ENABLED=1: the routes are not even mounted (404). Defaults are the contract's.
const SyncEnv = z.object({
  SYNC_ENABLED: z.enum(["0", "1"]).default("0"),
  SYNC_CLOCK_SKEW_HOURS: z.coerce.number().positive().default(24),
  SYNC_TOMBSTONE_DAYS: z.coerce.number().positive().default(90),
  SYNC_FREEZE_DAYS: z.coerce.number().positive().default(90),
  SYNC_EXPORT_DAYS: z.coerce.number().positive().default(30),
  SYNC_PUSH_PER_MINUTE: z.coerce.number().int().positive().default(120),
  SYNC_PULL_PER_MINUTE: z.coerce.number().int().positive().default(240),
  SYNC_MAX_RECORD_BYTES: z.coerce.number().int().positive().default(2 * 1024 * 1024),
  SYNC_MAX_PUSH_RECORDS: z.coerce.number().int().positive().default(100),
  SYNC_MAX_PUSH_BYTES: z.coerce.number().int().positive().default(8 * 1024 * 1024),
  SYNC_MAX_OBJECTS: z.coerce.number().int().positive().default(100_000),
  SYNC_MAX_DEVICES: z.coerce.number().int().positive().default(10),
  // Rejects ciphertext whose version byte is below this (never one above it).
  SYNC_MIN_CIPHERTEXT_VERSION: z.coerce.number().int().min(0).max(255).default(1),
  SYNC_MAINTENANCE_INTERVAL_SECONDS: z.coerce.number().positive().default(3600),
});

export type Config = z.infer<typeof Env> & z.infer<typeof RuntimeEnv> & z.infer<typeof SyncEnv>;

/** The IP_HASH_SALT a host that never set one gets. A public string: fine on a laptop, not behind real traffic. */
export const DEFAULT_IP_HASH_SALT = "skjald-cloud";

export function loadConfig(env: NodeJS.ProcessEnv = process.env): Config {
  const cfg = { ...Env.parse(env), ...RuntimeEnv.parse(env), ...SyncEnv.parse(env) };
  // The stored client-IP hash is only as private as its salt. With the public default anyone can rebuild an IP from a stored hash.
  if (cfg.NODE_ENV === "production" && cfg.IP_HASH_SALT === DEFAULT_IP_HASH_SALT) {
    throw new Error("IP_HASH_SALT must be set to a private random value when NODE_ENV=production (openssl rand -hex 32).");
  }
  return cfg;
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

/** The startup check runs for every NODE_ENV except development, test and staging (after trim and lower-case), so "Production" or " production" cannot skip it. */
export function isProductionLike(nodeEnv: string): boolean {
  return !["development", "test", "staging"].includes(nodeEnv.trim().toLowerCase());
}

/**
 * Refuses to start a production service that would quietly break its own privacy promises. Returns the problems (empty: fine).
 * Not run in tests or development. `speechProviders` are the providers of every language route (Routes.providers()).
 * - Speech to text: OpenRouter's transcription call has no provider pinning in this code (no zdr, no allow-list), so a production
 *   service may only use azure-speech (a resource in an EU region) or openai-compatible (our own worker) routes, for every language.
 * - Write-up: must be Bedrock with an eu. inference profile (the id and region are validated by the schema above).
 * - Secrets: IP_HASH_SALT also keys the stored sign-in codes; the built-in default is public.
 * ALLOW_NON_EU_PROCESSING=1 turns the first two into warnings (the caller logs them); the secret check never relaxes.
 */
export function assertProductionSafe(cfg: Config, speechProviders: string[]): { errors: string[]; warnings: string[] } {
  const errors: string[] = [];
  const euProblems: string[] = [];
  if (!isProductionLike(cfg.NODE_ENV)) return { errors, warnings: [] };
  if (speechProviders.includes("openrouter")) euProblems.push("speech to text goes to OpenRouter, which this service cannot pin to the EU or to zero retention: set TRANSCRIBE_ROUTES with a \"default\" route (and one per language) of provider azure-speech (EU resource) or openai-compatible");
  if (!cfg.OUTCOME_BEDROCK_MODEL_ID) euProblems.push("the write-up is not on the EU path: set OUTCOME_BEDROCK_MODEL_ID (eu. inference profile), BEDROCK_API_KEY and BEDROCK_REGION");
  if (!cfg.IP_HASH_SALT || cfg.IP_HASH_SALT.trim() === "skjald-cloud" || cfg.IP_HASH_SALT.trim().length < 16) errors.push("IP_HASH_SALT is empty, the public default or shorter than 16 characters: set a random value (openssl rand -hex 32)");
  if (cfg.ALLOW_NON_EU_PROCESSING === "1") return { errors, warnings: euProblems };
  return { errors: [...errors, ...euProblems.map((e) => `${e} (or ALLOW_NON_EU_PROCESSING=1 to run knowingly without EU pinning)`)], warnings: [] };
}
