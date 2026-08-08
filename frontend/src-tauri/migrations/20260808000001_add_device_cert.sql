-- Local device cert cache (vaerksted-auth-and-sync M3, design doc §6 step 3:
-- "the device sends its public key: POST /devices -> vaerksted-auth issues a
-- device certificate ... The device stores this cert; the password/session
-- token is not retained.").
--
-- This table stores exactly what vaerksted-auth's `POST /devices` response
-- returns verbatim (design doc §5's `device_cert` shape): the server-assigned
-- `device_id` (a UUID minted by vaerksted-auth -- distinct from M1's local
-- `device_identity.device_id`, which is a purely local pre-server
-- identifier and is never sent to or accepted by the server), the
-- `identity_id` it's issued under, the device's own public key, an
-- `expires_at` TTL, and vaerksted-auth's signature over the cert.
--
-- Exactly one row per install (mirrors `device_identity`) -- a fresh
-- `enable_sync` call (or a renewal) replaces it via upsert. Cert
-- expiry/absence never gates local functionality (§6's hard invariant) --
-- see `sync::commands::get_sync_status`.
CREATE TABLE IF NOT EXISTS device_cert (
    device_id TEXT PRIMARY KEY,
    identity_id TEXT NOT NULL,
    public_key TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    signature TEXT NOT NULL
);
