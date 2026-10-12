-- Microsoft Outlook/365 Calendar fast-follow to Phase 4: single-row OAuth
-- token storage for the connected Microsoft account, mirroring
-- google_calendar_connection's shape exactly (separate table per the
-- mirror-pattern architecture, so both providers can be connected at once).
CREATE TABLE IF NOT EXISTS microsoft_calendar_connection (
    id TEXT PRIMARY KEY CHECK (id = '1'),
    microsoft_account_email TEXT NOT NULL,
    access_token TEXT NOT NULL,
    refresh_token TEXT NOT NULL,
    token_expires_at TEXT NOT NULL,
    scope TEXT NOT NULL,
    connected_at TEXT NOT NULL
);
