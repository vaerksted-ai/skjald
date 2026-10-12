import type { Migration } from "./types.js";

/**
 * Migrations for: sync (contract-v4-sync.md): devices, encrypted sync objects, per-account sync state, sync plan limits.
 * Reserved version range: 500 to 549. Append only; never edit a step that has shipped.
 *
 * ADDITIVE ONLY: new tables, nothing altered. The per-tier limits live in `sync_plans` instead of new columns on `tiers`,
 * and every table references `accounts` with ON DELETE CASCADE, so deleting an account erases its sync data in the same
 * statement as today's deletion. The tables stay empty (and the routes are not mounted) unless SYNC_ENABLED=1.
 */
export const SYNC_MIGRATIONS: ReadonlyArray<Migration> = [
  {
    version: 500,
    name: "sync_devices_objects_state_plans",
    sql: `
-- Sync allowance per tier (contract 7.1 and 7.3). The numbers are PLACEHOLDERS: TODO(product). An UPDATE is enough; nothing is cached.
-- A tier without a row here has no sync. byte_ceiling is the hidden safety net, never shown in the app.
CREATE TABLE sync_plans (
  tier_id       text PRIMARY KEY REFERENCES tiers(id) ON UPDATE CASCADE ON DELETE CASCADE,
  sync_hours    int NOT NULL CHECK (sync_hours > 0),
  byte_ceiling  bigint NOT NULL CHECK (byte_ceiling > 0)
);
INSERT INTO sync_plans (tier_id, sync_hours, byte_ceiling)
  SELECT id, 200, 314572800 FROM tiers WHERE id = 'personal';   -- 200 h, 300 MiB. TODO(product)
INSERT INTO sync_plans (tier_id, sync_hours, byte_ceiling)
  SELECT id, 1000, 1610612736 FROM tiers WHERE id = 'business'; -- 1,000 h, 1.5 GiB. TODO(product)

-- A device is bound to the session it signed in with: when the session goes (sign-out), session_id becomes NULL and the
-- device is revoked in effect. The device name is stored in clear (contract OPEN D1, recommended answer).
CREATE TABLE devices (
  id                      uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  account_id              uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  name                    text NOT NULL,
  platform                text NOT NULL CHECK (platform IN ('ios','ipados','macos','windows')),
  app_version             text NOT NULL DEFAULT '',
  created_at              timestamptz NOT NULL DEFAULT now(),
  last_seen_at            timestamptz NOT NULL DEFAULT now(),
  session_id              uuid UNIQUE REFERENCES sessions(id) ON DELETE SET NULL,
  revoked_at              timestamptz,
  sync_enabled_at         timestamptz,
  last_pull_cursor_seen   bigint NOT NULL DEFAULT 0
);
CREATE INDEX devices_account ON devices (account_id);

-- One counter row per account: seq assignment, the compaction watermark, the freeze window, the counters for quotas.
CREATE TABLE sync_state (
  account_id              uuid PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
  next_seq                bigint NOT NULL DEFAULT 1,       -- the next seq to assign; the account's cursor is next_seq - 1
  compacted_through_seq   bigint NOT NULL DEFAULT 0,
  object_count            int NOT NULL DEFAULT 0,          -- rows in sync_objects, tombstones included
  bytes_stored            bigint NOT NULL DEFAULT 0,       -- sum of ciphertext sizes
  frozen_at               timestamptz,
  frozen_until            timestamptz,
  export_until            timestamptz,
  erased_at               timestamptz,
  keyring                 jsonb,                           -- code-wrapped data key blobs (contract 13); opaque to the server
  created_at              timestamptz NOT NULL DEFAULT now()
);

-- The records. ciphertext is opaque: the server never parses it. No origin device column (contract OPEN M2, recommended answer).
CREATE TABLE sync_objects (
  account_id    uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  object_id     text NOT NULL,
  kind          text NOT NULL,
  hlc           text NOT NULL COLLATE "C",
  deleted       boolean NOT NULL DEFAULT false,
  ciphertext    bytea NOT NULL,
  size          int NOT NULL,
  seq           bigint NOT NULL,
  received_at   timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (account_id, object_id),
  UNIQUE (account_id, seq)
);
CREATE INDEX sync_objects_tombstones ON sync_objects (received_at) WHERE deleted;`,
  },
];
