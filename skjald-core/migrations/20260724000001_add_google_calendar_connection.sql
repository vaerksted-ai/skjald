-- Phase 4: single-row OAuth token storage for the connected Google account,
-- mirroring local_api_settings' single-row shape. Plaintext, matching the
-- existing precedent for LLM API keys / webhook secret (no OS keychain
-- integration exists in this app) -- tokens must be read back to call the
-- Calendar API and to refresh.
CREATE TABLE IF NOT EXISTS google_calendar_connection (
    id TEXT PRIMARY KEY CHECK (id = '1'),
    google_account_email TEXT NOT NULL,
    access_token TEXT NOT NULL,
    refresh_token TEXT NOT NULL,
    token_expires_at TEXT NOT NULL,
    scope TEXT NOT NULL,
    connected_at TEXT NOT NULL
);
