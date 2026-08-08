-- Sync engine local state (vaerksted-auth-and-sync M4, design doc §9: "per-field
-- last-write-wins, keyed by (device_id, logical_clock)"). Extends M3's
-- `device_cert` table with the local bookkeeping the sync engine needs to
-- queue outgoing edits, resolve incoming ones, and remember how far it has
-- caught up with the relay (`apps/vaerksted-sync`, M4's server half).
--
-- None of these tables gate local functionality -- they only feed the
-- background outbox/WS workers in `sync::outbox_worker` / `sync::ws_client`,
-- which themselves only run once a valid `device_cert` exists (§6's hard
-- invariant, carried forward from M3).

-- Outbound queue of local field edits not yet confirmed pushed to
-- vaerksted-sync. A row is inserted synchronously right after a local write
-- succeeds (see `sync::engine::record_local_edit`, called from
-- `MeetingsRepository::update_meeting_title`/`update_meeting_name` and
-- `SummaryProcessesRepository::update_meeting_summary`) and stays here,
-- `pushed_at IS NULL`, until `sync::outbox_worker` successfully POSTs it to
-- `/sync/push`. Never deleted on success -- `pushed_at` is set instead, so
-- the table doubles as a local audit trail of everything this device has
-- ever queued to sync.
CREATE TABLE IF NOT EXISTS sync_outbox (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    meeting_id TEXT NOT NULL,
    field TEXT NOT NULL,
    logical_clock INTEGER NOT NULL,
    payload TEXT NOT NULL,
    created_at TEXT NOT NULL,
    pushed_at TEXT  -- NULL until successfully POSTed
);

CREATE INDEX IF NOT EXISTS idx_sync_outbox_undelivered ON sync_outbox(pushed_at, id);

-- Per-(meeting, field) last-write-wins state: which device's write currently
-- "wins," and at what logical clock value. Updated two ways:
--   1. Unconditionally, the instant a local edit happens (a local write
--      always wins locally -- see design doc's "Sync engine logic" step 1).
--   2. Conditionally, when an incoming blob (pull catch-up or live WS push)
--      beats what's stored here -- see `sync::engine::should_apply_incoming`.
CREATE TABLE IF NOT EXISTS sync_field_state (
    meeting_id TEXT NOT NULL,
    field TEXT NOT NULL,
    device_id TEXT NOT NULL,     -- which device's write currently "wins" this field
    logical_clock INTEGER NOT NULL,
    PRIMARY KEY (meeting_id, field)
);

-- Single-row cursor: `local_logical_clock` is this device's own monotonic,
-- ever-increasing per-device edit counter (incremented on every local edit,
-- regardless of field -- not derived from a timestamp). `last_server_seq` is
-- the highest server-assigned global sequence number this device has
-- consumed from `/sync/pull` or the WS stream, used as the `?since=`
-- watermark for the next catch-up. These are deliberately different
-- counters in different id spaces -- see design doc's pull section.
CREATE TABLE IF NOT EXISTS sync_watermark (
    id INTEGER PRIMARY KEY CHECK (id = 1),  -- single row
    last_server_seq INTEGER NOT NULL DEFAULT 0,
    local_logical_clock INTEGER NOT NULL DEFAULT 0
);
