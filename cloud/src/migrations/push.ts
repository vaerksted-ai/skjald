import type { Migration } from "./types.js";

/**
 * Migrations for: push tokens, outcome rewrite counters.
 * Reserved version range: 350 to 399. Append only; never edit a step that has shipped.
 */
export const PUSH_MIGRATIONS: ReadonlyArray<Migration> = [
  {
    version: 350,
    name: "push_tokens_and_outcome_rewrites",
    sql: `
CREATE TABLE IF NOT EXISTS push_tokens (
  token        text PRIMARY KEY,
  account_id   uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  platform     text NOT NULL,
  environment  text NOT NULL,
  created_at   timestamptz NOT NULL DEFAULT now(),
  last_used_at timestamptz
);
CREATE INDEX IF NOT EXISTS push_tokens_account ON push_tokens (account_id);
CREATE TABLE IF NOT EXISTS outcome_rewrites (
  account_id uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  day        date NOT NULL,
  count      int  NOT NULL DEFAULT 0,
  PRIMARY KEY (account_id, day)
);`,
  },
];
