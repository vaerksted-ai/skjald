-- Local device identity (vaerksted-auth-and-sync M1, design doc §6 step 1 /
-- §7 `LocalOnly` state). Every Skjald install generates an Ed25519 keypair
-- entirely offline on first run; the private key is stored in the OS
-- keychain only (never here), and this table holds just the public half plus
-- a generated device_id. Exactly one row per install -- see
-- `database::repositories::identity::IdentityRepository`.
--
-- No server exists yet at M1: this table has no `identity_id`/`device_cert`
-- columns and nothing here is ever synced or sent over the network. Those
-- arrive in M3 ("Enable sync"), as a separate migration.
CREATE TABLE IF NOT EXISTS device_identity (
    device_id TEXT PRIMARY KEY,
    public_key TEXT NOT NULL,
    platform TEXT NOT NULL,
    created_at TEXT NOT NULL
);
