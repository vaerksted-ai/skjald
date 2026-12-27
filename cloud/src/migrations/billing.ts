import type { Migration } from "./types.js";

/**
 * Migrations for: tiers, subscriptions, Apple notifications, usage in words.
 * Reserved version range: 200 to 299. Append only; never edit a step that has shipped.
 * They run after every lower-numbered step (the base steps 1 and 2 and any earlier range), so
 * they may reference tables created there (accounts, jobs.account_id).
 */
export const BILLING_MIGRATIONS: ReadonlyArray<Migration> = [
  {
    version: 200,
    name: "tiers_subscriptions_usage_words",
    sql: `
-- Tiers. The numbers are PLACEHOLDERS the owner will change (an UPDATE is enough; nothing is cached).
-- 'trial' is not bought: it is the one-off allowance every account starts with.
CREATE TABLE tiers (
  id               text PRIMARY KEY,
  name             text NOT NULL,
  words_per_period int  NOT NULL CHECK (words_per_period >= 0),
  rank             int  NOT NULL UNIQUE,
  active           boolean NOT NULL DEFAULT true
);
INSERT INTO tiers (id, name, words_per_period, rank) VALUES
  ('trial',   'Trial',   10000,    0),
  ('starter', 'Starter', 100000,   1),
  ('plus',    'Plus',    300000,   2),
  ('pro',     'Pro',     1000000,  3);

-- One row per Apple subscription (original transaction). account_id is NULL until the account is known
-- (a notification can arrive before the app registers the transaction).
CREATE TABLE subscriptions (
  id                       uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  account_id               uuid REFERENCES accounts(id) ON DELETE CASCADE,
  original_transaction_id  text NOT NULL UNIQUE,
  product_id               text NOT NULL,
  tier_id                  text REFERENCES tiers(id),
  next_product_id          text,                       -- the product Apple will renew into (a downgrade waits for the renewal)
  status                   text NOT NULL CHECK (status IN ('active','grace','billing_retry','expired','revoked')),
  original_purchase_date   timestamptz NOT NULL,       -- monthly usage windows count from here
  period_start             timestamptz NOT NULL,
  period_end               timestamptz NOT NULL,       -- access ends here (the grace end while status = grace; now() when revoked)
  will_renew               boolean NOT NULL DEFAULT true,
  environment              text NOT NULL,              -- sandbox | production, read from the transaction
  app_account_token        uuid,
  last_notification_at     timestamptz,
  created_at               timestamptz NOT NULL DEFAULT now(),
  updated_at               timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX subscriptions_account ON subscriptions (account_id) WHERE account_id IS NOT NULL;

CREATE TABLE apple_notifications (
  notification_uuid text PRIMARY KEY,
  type              text NOT NULL,
  subtype           text,
  received_at       timestamptz NOT NULL DEFAULT now(),
  payload_hash      text NOT NULL
);

-- Words a job reserved at submit (an estimate, counted while the job is in flight) and the real count at 'done'.
ALTER TABLE jobs ADD COLUMN IF NOT EXISTS reserved_words int NOT NULL DEFAULT 0;
ALTER TABLE jobs ADD COLUMN IF NOT EXISTS words int;
ALTER TABLE jobs ADD COLUMN IF NOT EXISTS finished_at timestamptz;

-- What an account has used, one row per finished job. A table of its own (not a column of jobs) so that
-- deleting a job, or the retention purge, can never hand words back. Removed with the account.
CREATE TABLE usage_words (
  job_id      uuid PRIMARY KEY,
  account_id  uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  words       int NOT NULL,
  on_trial    boolean NOT NULL,
  counted_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX usage_words_account ON usage_words (account_id, counted_at);

-- The usage ledger of the retention rule: the jobs row stays when its content is purged.
CREATE VIEW usage_ledger AS
  SELECT id, account_id, status, audio_seconds, words, cost_usd, model, language, created_at, finished_at
  FROM jobs WHERE account_id IS NOT NULL;`,
  },
  {
    version: 201,
    name: "tiers_named_after_products",
    // The paid tiers carry the names of the App Store products they are bought through: Personal Cloud (3002) and
    // Business (3003). The ids change with the names, so subscriptions.tier_id follows (ON UPDATE CASCADE). 'pro' is
    // not sold and keeps its name.
    sql: `
ALTER TABLE subscriptions DROP CONSTRAINT subscriptions_tier_id_fkey;
ALTER TABLE subscriptions ADD CONSTRAINT subscriptions_tier_id_fkey
  FOREIGN KEY (tier_id) REFERENCES tiers(id) ON UPDATE CASCADE;
UPDATE tiers SET id = 'personal', name = 'Personal Cloud' WHERE id = 'starter';
UPDATE tiers SET id = 'business', name = 'Business' WHERE id = 'plus';`,
  },
  {
    version: 202,
    name: "stripe_subscriptions",
    // A Stripe subscription is a row of the same table as an Apple one, so the plan, the quota and /v1/me need no second code
    // path: original_transaction_id is "stripe:<subscription id>", product_id the price's lookup key. `provider` says which store.
    // stripe_events makes a webhook delivery harmless to repeat (Stripe retries, and delivers an event more than once).
    sql: `
ALTER TABLE accounts ADD COLUMN IF NOT EXISTS stripe_customer_id text UNIQUE;
ALTER TABLE subscriptions ADD COLUMN IF NOT EXISTS provider text NOT NULL DEFAULT 'apple' CHECK (provider IN ('apple','stripe'));
CREATE TABLE stripe_events (
  id          text PRIMARY KEY,
  type        text NOT NULL,
  received_at timestamptz NOT NULL DEFAULT now()
);`,
  },
  {
    version: 203,
    name: "enterprise_tier",
    // Enterprise is not bought through a store: an account whose email domain is in ENTERPRISE_EMAIL_DOMAINS is on it
    // (billed outside the app, by invoice). The word limit is a PLACEHOLDER the owner will change (an UPDATE is enough).
    sql: `
INSERT INTO tiers (id, name, words_per_period, rank) VALUES ('enterprise', 'Enterprise', 5000000, 4);`,
  },
  {
    version: 204,
    name: "organizations",
    // A flat enterprise contract: one organization owns some email domains and one monthly word POOL that every member draws
    // from (no seats). Billed outside the app, by invoice. `contract_start`/`contract_end` bound it; outside them, or when
    // `status` is not 'active', members fall back to their own plan or the trial. Members are found by email domain, so there
    // is no membership table and no invite flow (no SSO either: see docs/ENTERPRISE.md).
    sql: `
CREATE TABLE organizations (
  id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  name           text NOT NULL,
  status         text NOT NULL DEFAULT 'active' CHECK (status IN ('active','suspended')),
  pool_words     bigint NOT NULL CHECK (pool_words >= 0),
  contract_start timestamptz NOT NULL DEFAULT now(),
  contract_end   timestamptz,
  note           text,
  created_at     timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE organization_domains (
  domain text PRIMARY KEY CHECK (domain = lower(domain) AND domain <> ''),
  org_id uuid NOT NULL REFERENCES organizations(id) ON DELETE CASCADE
);`,
  },
  {
    version: 205,
    name: "entry_tier",
    // The entry plan: Minimum at 19 kr (renamed and repriced from 10 kr on 20 Nov 2026), bought through App Store product 3004
    // (ASSUMED id, see APPLE_PRODUCT_TIERS). The CCO retired it for sale on 16 Dec 2026, so no surface or price map sells it;
    // the row stays because a subscription that points at it must still resolve. It ranks between the trial and Personal Cloud,
    // so the ranks above it move up by one. rank is UNIQUE and checked row by row, so the shift goes through an offset (a single
    // `rank = rank + 1` can hit a row that has not moved yet). Shifting by rank, not by id, keeps this step valid on a database
    // where 201 has not renamed the paid tiers yet. The 18,000 words (2 h at 150 words a minute) and the name are PLACEHOLDERS
    // the owner will change (an UPDATE is enough).
    sql: `
UPDATE tiers SET rank = rank + 100 WHERE rank >= 1;
UPDATE tiers SET rank = rank - 99 WHERE rank >= 101;
INSERT INTO tiers (id, name, words_per_period, rank) VALUES ('entry', 'Skjald Entry', 18000, 1);`,
  },
  {
    version: 206,
    name: "lower_paid_word_limits",
    // Personal Cloud goes from 100,000 to 70,000 words a period and Business from 300,000 to 170,000, so the service grants what the
    // iPhone app shows. The entry tier (18,000) and the trial are untouched. By id: 201 has renamed the paid tiers by now.
    sql: `
UPDATE tiers SET words_per_period = 70000 WHERE id = 'personal';
UPDATE tiers SET words_per_period = 170000 WHERE id = 'business';`,
  },
  {
    version: 207,
    name: "cloud_29_and_59_tiers",
    // The two card plans of 10 Dec 2026, Cloud 29 and Cloud 59 (kr a month, VAT included). The allowance is in hours a month turned into words
    // at 150 words a minute, the server's own WORDS_PER_AUDIO_MINUTE: 4 hours is 36,000 words and 9 hours is 81,000. The old personal and
    // business tiers stay, so a subscription row that points at them still resolves. rank decides which plan wins when an account holds
    // two, so the new rows sit by allowance: trial, entry, Cloud 29, Personal, Cloud 59, Business, Pro, Enterprise. rank is UNIQUE and
    // checked row by row, so the rows that move go through an offset first (a direct shift can hit a row that has not moved yet).
    sql: `
UPDATE tiers SET rank = rank + 100 WHERE rank >= 2;
INSERT INTO tiers (id, name, words_per_period, rank) VALUES
  ('cloud29', 'Cloud 29', 36000, 2),
  ('cloud59', 'Cloud 59', 81000, 4);
UPDATE tiers SET rank = 3 WHERE id = 'personal';
UPDATE tiers SET rank = 5 WHERE id = 'business';
UPDATE tiers SET rank = 6 WHERE id = 'pro';
UPDATE tiers SET rank = 7 WHERE id = 'enterprise';`,
  },
  {
    version: 208,
    name: "cloud_topups",
    // Extra Cloud hours bought one time (a Stripe Checkout in payment mode). One row per paid checkout session: the primary key makes
    // a repeated webhook harmless. The balance is what was bought minus what jobs took from it (usage_words.from_topup), so it carries
    // over from one period to the next and only starts to be used once the plan's own words for the period are gone.
    sql: `
CREATE TABLE topups (
  id          text PRIMARY KEY,
  account_id  uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  hours       int NOT NULL CHECK (hours > 0),
  words       int NOT NULL CHECK (words > 0),
  amount      int,
  currency    text,
  created_at  timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX topups_account ON topups (account_id);
ALTER TABLE usage_words ADD COLUMN IF NOT EXISTS from_topup int NOT NULL DEFAULT 0;`,
  },
  {
    version: 209,
    name: "topup_refunds",
    // A refunded top-up stays as a row (so a repeated purchase event cannot credit it again) but no longer counts toward the balance.
    // payment_intent is the Stripe payment behind a card top-up: a refund event names the payment, not the Checkout session.
    // absorbed_words is the part of a refunded pack that was already spent: it stays counted as used, so it is not taken from the next pack.
    sql: `
ALTER TABLE topups ADD COLUMN IF NOT EXISTS refunded_at timestamptz;
ALTER TABLE topups ADD COLUMN IF NOT EXISTS payment_intent text;
ALTER TABLE topups ADD COLUMN IF NOT EXISTS absorbed_words bigint NOT NULL DEFAULT 0;
CREATE INDEX IF NOT EXISTS topups_payment_intent ON topups (payment_intent) WHERE payment_intent IS NOT NULL;`,
  },
  {
    version: 210,
    name: "cloud_unlimited_tier",
    // Cloud Unlimited, 149 kr a month incl VAT (Sebastian, 17 Dec 2026). It reads as unlimited everywhere a person looks; the fair-use line is
    // 60 hours a month, enforced here as words: 60 hours at 150 words a minute (the server's WORDS_PER_AUDIO_MINUTE) is 540,000 words. Past it
    // the job is refused like any plan past its allowance, and the app falls back to the device. rank decides which plan wins when an account
    // holds two, so the row sits by allowance, between Business (170,000) and Pro (1,000,000). rank is UNIQUE and checked row by row, so the
    // rows that move go through an offset first (a direct shift can hit a row that has not moved yet).
    sql: `
UPDATE tiers SET rank = rank + 100 WHERE rank >= 6;
INSERT INTO tiers (id, name, words_per_period, rank) VALUES ('cloudunlimited', 'Cloud Unlimited', 540000, 6);
UPDATE tiers SET rank = 7 WHERE id = 'pro';
UPDATE tiers SET rank = 8 WHERE id = 'enterprise';`,
  },
  {
    version: 211,
    name: "cloud_39_and_79_tiers_and_3h_trial",
    // The ladder of 26 Dec 2026 (Sebastian): Cloud 39 (6 hours) and Cloud 79 (14 hours) a month, and a 3 hour trial. Hours turn into words at the server's
    // own 9,000 words an hour (WORDS_PER_AUDIO_MINUTE 150): 6 hours is 54,000 words, 14 hours is 126,000 and 3 hours is 27,000. Cloud 29 and Cloud 59 stay,
    // because a subscription row that points at them must still resolve (nothing was submitted to Apple on them, but a card plan may exist). They are
    // not sold on the new ladder. rank decides which plan wins when an account holds two, so the new rows sit by allowance. rank is UNIQUE and
    // checked row by row, so the rows that move go through an offset first.
    sql: `
UPDATE tiers SET rank = rank + 100 WHERE rank >= 3;
INSERT INTO tiers (id, name, words_per_period, rank) VALUES
  ('cloud39', 'Cloud 39', 54000, 3),
  ('cloud79', 'Cloud 79', 126000, 6);
UPDATE tiers SET rank = 4 WHERE id = 'personal';
UPDATE tiers SET rank = 5 WHERE id = 'cloud59';
UPDATE tiers SET rank = 7 WHERE id = 'business';
UPDATE tiers SET rank = 8 WHERE id = 'cloudunlimited';
UPDATE tiers SET rank = 9 WHERE id = 'pro';
UPDATE tiers SET rank = 10 WHERE id = 'enterprise';
UPDATE tiers SET words_per_period = 27000 WHERE id = 'trial';
-- The trial is once per Apple account, also after the account is deleted: the words used are kept here under a hash of the Apple id (no other data).
CREATE TABLE trial_spent (
  apple_sub_hash text PRIMARY KEY,
  words          bigint NOT NULL CHECK (words >= 0)
);`,
  },
  {
    version: 212,
    name: "cloud_unlimited_30h_fair_use",
    // Cloud Unlimited's fair-use line is 30 hours a month, not 60 (Sebastian, 17 Dec 2026; the CCO's price map of 27 Dec 2026). At 150 words a minute
    // (WORDS_PER_AUDIO_MINUTE) 30 hours is 270,000 words. Migration 210 already ran with 540,000 on staging, so this is a new step and not an edit of 210.
    // A plain value update: rank and every subscription row stay as they are.
    sql: `UPDATE tiers SET words_per_period = 270000 WHERE id = 'cloudunlimited';`,
  },
];
