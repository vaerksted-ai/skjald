-- Inbound local REST API settings: loopback-only server gated by a hashed
-- API key, disabled by default. Single-row table (id = '1'), kept separate
-- from `settings` since this is a distinct, security-sensitive concern
-- checked on every inbound request rather than read occasionally.
CREATE TABLE IF NOT EXISTS local_api_settings (
    id TEXT PRIMARY KEY DEFAULT '1',
    enabled INTEGER NOT NULL DEFAULT 0,
    port INTEGER NOT NULL DEFAULT 4757,
    hashed_api_key TEXT,
    key_created_at TEXT
);
