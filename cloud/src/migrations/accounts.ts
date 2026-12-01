import type { Migration } from "./types.js";

/**
 * Migrations for: accounts, sessions, devices, email codes.
 * Reserved version range: 100 to 199. Append only; never edit a step that has shipped.
 * They run after every lower-numbered step (the base steps 1 and 2 and any earlier range), so
 * they may reference tables created there.
 *
 * The v2 `installs`, `entitlements` and `usage` tables are left in place (unused by the v3 code);
 * dropping them is a separate, deliberate step once no deployment needs them.
 */
export const ACCOUNTS_MIGRATIONS: ReadonlyArray<Migration> = [
  {
    version: 100,
    name: "accounts_sessions_email_codes",
    sql: `
-- email is stored lowercased (the code lowercases it; the CHECK keeps it so), so a plain unique index is case-insensitive.
CREATE TABLE accounts (
  id                 uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  email              text UNIQUE CHECK (email = lower(email)),
  apple_sub          text UNIQUE,
  app_account_token  uuid NOT NULL UNIQUE DEFAULT gen_random_uuid(),   -- handed to StoreKit as appAccountToken
  created_at         timestamptz NOT NULL DEFAULT now(),
  last_seen_at       timestamptz NOT NULL DEFAULT now()
);
-- Only the SHA-256 of the bearer token is stored.
CREATE TABLE sessions (
  id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  token_hash    text NOT NULL UNIQUE,
  account_id    uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  platform      text NOT NULL,
  app_version   text NOT NULL,
  device_name   text,
  created_at    timestamptz NOT NULL DEFAULT now(),
  last_used_at  timestamptz NOT NULL DEFAULT now(),
  expires_at    timestamptz NOT NULL
);
CREATE INDEX sessions_account ON sessions (account_id);
CREATE INDEX sessions_expiry ON sessions (expires_at);
-- One live code per address. Only a keyed hash of the code is stored.
CREATE TABLE email_codes (
  email           text PRIMARY KEY,
  code_hash       text NOT NULL,
  expires_at      timestamptz NOT NULL,
  attempts        int NOT NULL DEFAULT 0,
  created_ip_hash text,
  created_at      timestamptz NOT NULL DEFAULT now()
);
ALTER TABLE jobs ADD COLUMN account_id uuid REFERENCES accounts(id) ON DELETE CASCADE;
CREATE INDEX jobs_account ON jobs (account_id) WHERE account_id IS NOT NULL;`,
  },
  {
    version: 110,
    name: "accounts_apple_refresh_token",
    // AES-256-GCM ciphertext of the Sign in with Apple refresh token ("v1.iv.tag.ct"); revoked when the account is deleted.
    sql: `ALTER TABLE accounts ADD COLUMN apple_refresh_token_enc text;`,
  },
  {
    version: 120,
    name: "accounts_google_sub",
    // Sign in with Google: the ID token's stable `sub`. Same account as an email-code sign-in when Google says the address is verified.
    sql: `ALTER TABLE accounts ADD COLUMN google_sub text UNIQUE;`,
  },
];
