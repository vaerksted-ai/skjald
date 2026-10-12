import type { Config } from "../config.js";
import type { Pool } from "../db.js";

/** The kinds of object the server accepts (contract section 4; adding one needs a server release). typed, quotes, markers and gaps were added with the sync engine. */
export const KINDS = ["meeting", "outcome", "notes", "ticks", "tag", "lines", "edits", "speakers", "typed", "quotes", "markers", "gaps"] as const;
// "/" is allowed: the contract's own object ids are "<meetingId>/<kind>[/<subkey>]" (section 4), which the first
// version of this pattern would have refused. Added with the sync engine; the client sends exactly these ids.
const OBJECT_ID = /^[A-Za-z0-9_.:/-]{1,128}$/;
const HLC = /^\d{13}-\d{5}-[0-9a-f]{8}$/;
const BASE64 = /^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/;
export const PAGE_BYTES = 4 * 1024 * 1024;

export type RecordCode = "too_large" | "quota_objects" | "quota_bytes" | "clock_ahead" | "bad_ciphertext_version" | "bad_object_id" | "bad_kind" | "bad_request";

export interface PushResult {
  objectId: string | null;
  hlc: string | null;
  status: "accepted" | "duplicate" | "superseded" | "rejected";
  seq: number | null;
  code: RecordCode | null;
  storedHlc: string | null;
}

export interface Change {
  objectId: string;
  kind: string;
  hlc: string;
  deleted: boolean;
  ciphertext: string;
  size: number;
  seq: number;
}

const rejected = (objectId: unknown, hlc: unknown, code: RecordCode): PushResult => ({
  objectId: typeof objectId === "string" ? objectId : null,
  hlc: typeof hlc === "string" ? hlc : null,
  status: "rejected",
  seq: null,
  code,
  storedHlc: null,
});

/** The wall-clock part of an HLC ("<wallMs 13 digits>-..."). */
export const hlcWallMs = (hlc: string) => Number(hlc.slice(0, 13));

export type PushOutcome = { snapshotRequired: true } | { snapshotRequired: false; results: PushResult[]; cursor: string; accepted: number };

/**
 * Applies a batch for one account in ONE transaction. The account's sync_state row is locked for the duration, which serialises
 * pushes per account: seq stays monotonic and the counters (and so the quotas) cannot race. Each record is judged alone.
 */
export async function pushChanges(pool: Pool, cfg: Config, accountId: string, deviceId: string, changes: unknown[], byteCeiling: number, now: Date): Promise<PushOutcome> {
  const client = await pool.connect();
  try {
    await client.query("BEGIN");
    await client.query("INSERT INTO sync_state (account_id) VALUES ($1) ON CONFLICT DO NOTHING", [accountId]);
    const st = (await client.query("SELECT next_seq, compacted_through_seq, object_count, bytes_stored FROM sync_state WHERE account_id = $1 FOR UPDATE", [accountId])).rows[0];
    let nextSeq = Number(st.next_seq);
    let count = Number(st.object_count);
    let bytes = Number(st.bytes_stored);
    const compacted = Number(st.compacted_through_seq);
    if (compacted > 0) {
      const seen = Number((await client.query("SELECT last_pull_cursor_seen FROM devices WHERE id = $1", [deviceId])).rows[0]?.last_pull_cursor_seen ?? 0);
      if (seen < compacted) {
        await client.query("ROLLBACK");
        return { snapshotRequired: true };
      }
    }
    const results: PushResult[] = [];
    let accepted = 0;
    const skewLimit = now.getTime() + cfg.SYNC_CLOCK_SKEW_HOURS * 3600_000;
    for (const raw of changes) {
      const c = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
      const { objectId, kind, hlc } = c;
      if (typeof objectId !== "string" || !OBJECT_ID.test(objectId)) {
        results.push(rejected(objectId, hlc, "bad_object_id"));
        continue;
      }
      if (typeof kind !== "string" || !(KINDS as readonly string[]).includes(kind)) {
        results.push(rejected(objectId, hlc, "bad_kind"));
        continue;
      }
      if (typeof hlc !== "string" || !HLC.test(hlc) || (c.deleted !== undefined && typeof c.deleted !== "boolean")) {
        results.push(rejected(objectId, hlc, "bad_request"));
        continue;
      }
      if (hlcWallMs(hlc) > skewLimit) {
        results.push(rejected(objectId, hlc, "clock_ahead"));
        continue;
      }
      const deleted = c.deleted === true;
      let data: Buffer = Buffer.alloc(0); // a tombstone carries no ciphertext; whatever was sent is ignored
      if (!deleted) {
        if (typeof c.ciphertext !== "string" || !BASE64.test(c.ciphertext)) {
          results.push(rejected(objectId, hlc, "bad_ciphertext_version"));
          continue;
        }
        data = Buffer.from(c.ciphertext, "base64");
        if (data.length > cfg.SYNC_MAX_RECORD_BYTES) {
          results.push(rejected(objectId, hlc, "too_large"));
          continue;
        }
        // The only thing looked at inside the blob: the format version byte.
        if (data.length < 1 || data[0]! < cfg.SYNC_MIN_CIPHERTEXT_VERSION) {
          results.push(rejected(objectId, hlc, "bad_ciphertext_version"));
          continue;
        }
      }
      const cur = (await client.query("SELECT hlc, seq, size FROM sync_objects WHERE account_id = $1 AND object_id = $2", [accountId, objectId])).rows[0];
      if (cur && cur.hlc === hlc) {
        results.push({ objectId, hlc, status: "duplicate", seq: Number(cur.seq), code: null, storedHlc: null });
        continue;
      }
      if (cur && cur.hlc > hlc) {
        results.push({ objectId, hlc, status: "superseded", seq: Number(cur.seq), code: null, storedHlc: cur.hlc });
        continue;
      }
      const delta = data.length - (cur ? Number(cur.size) : 0);
      if (!cur && count + 1 > cfg.SYNC_MAX_OBJECTS) {
        results.push(rejected(objectId, hlc, "quota_objects"));
        continue;
      }
      if (delta > 0 && bytes + delta > byteCeiling) {
        results.push(rejected(objectId, hlc, "quota_bytes"));
        continue;
      }
      const seq = nextSeq++;
      await client.query(
        `INSERT INTO sync_objects (account_id, object_id, kind, hlc, deleted, ciphertext, size, seq, received_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
         ON CONFLICT (account_id, object_id) DO UPDATE SET kind = $3, hlc = $4, deleted = $5, ciphertext = $6, size = $7, seq = $8, received_at = $9`,
        [accountId, objectId, kind, hlc, deleted, data, data.length, seq, now],
      );
      if (!cur) count++;
      bytes += delta;
      accepted++;
      results.push({ objectId, hlc, status: "accepted", seq, code: null, storedHlc: null });
    }
    if (accepted) await client.query("UPDATE sync_state SET next_seq = $2, object_count = $3, bytes_stored = $4 WHERE account_id = $1", [accountId, nextSeq, count, bytes]);
    await client.query("COMMIT");
    // The account's cursor after this push. Other devices' changes may sit below it: a client pulls with its OWN cursor, not this one.
    return { snapshotRequired: false, results, cursor: String(nextSeq - 1), accepted };
  } catch (e) {
    await client.query("ROLLBACK").catch(() => {});
    throw e;
  } finally {
    client.release();
  }
}

export interface Page {
  changes: Change[];
  cursor: string;
  hasMore: boolean;
  snapshotRequired: boolean;
}

/** Parses a cursor: "123" (caught up to seq 123) or "s123" (inside a snapshot started from 0). null: malformed. */
export function parseCursor(raw: string | undefined | null): { seq: number; snapshot: boolean } | null {
  if (raw === undefined || raw === null || raw === "") return { seq: 0, snapshot: false };
  const m = /^(s?)(\d{1,15})$/.exec(raw);
  return m ? { seq: Number(m[2]), snapshot: m[1] === "s" } : null;
}

/**
 * One page of changes after `since`, ordered by seq. A page stops at `limit` records or PAGE_BYTES of ciphertext (at least one
 * record always fits). A cursor below the compaction watermark gets snapshotRequired (and no changes); "0" starts a snapshot, and
 * pages of one are cursored "s<seq>" so they are not mistaken for a stale cursor. The page that ends the data returns the plain
 * cursor, never below the watermark.
 */
export async function pullChanges(pool: Pool, accountId: string, deviceId: string | null, since: { seq: number; snapshot: boolean }, limit: number): Promise<Page> {
  const st = (await pool.query("SELECT compacted_through_seq FROM sync_state WHERE account_id = $1", [accountId])).rows[0];
  const compacted = st ? Number(st.compacted_through_seq) : 0;
  if (!since.snapshot && since.seq > 0 && since.seq < compacted) return { changes: [], cursor: String(since.seq), hasMore: false, snapshotRequired: true };

  const meta = (await pool.query("SELECT seq, size FROM sync_objects WHERE account_id = $1 AND seq > $2 ORDER BY seq LIMIT $3", [accountId, since.seq, limit + 1])).rows;
  const picked: number[] = [];
  let total = 0;
  for (const m of meta.slice(0, limit)) {
    if (picked.length && total + Number(m.size) > PAGE_BYTES) break;
    picked.push(Number(m.seq));
    total += Number(m.size);
  }
  const hasMore = meta.length > picked.length;
  const rows = picked.length
    ? (await pool.query("SELECT object_id, kind, hlc, deleted, ciphertext, size, seq FROM sync_objects WHERE account_id = $1 AND seq = ANY($2::bigint[]) ORDER BY seq", [accountId, picked])).rows
    : [];
  const changes: Change[] = rows.map((r) => ({
    objectId: r.object_id,
    kind: r.kind,
    hlc: r.hlc,
    deleted: r.deleted,
    ciphertext: (r.ciphertext as Buffer).toString("base64"),
    size: r.size,
    seq: Number(r.seq),
  }));
  const last = changes.length ? changes[changes.length - 1]!.seq : since.seq;
  const startedFromZero = since.snapshot || since.seq === 0;
  let cursor: string;
  if (hasMore) cursor = startedFromZero ? `s${last}` : String(last);
  else cursor = String(Math.max(last, compacted));
  // The device has this much now: remembered so a push after compaction knows whether a snapshot is still owed.
  if (deviceId) {
    const ack = hasMore ? (since.snapshot ? 0 : since.seq) : Math.max(last, compacted);
    if (ack > 0) await pool.query("UPDATE devices SET last_pull_cursor_seen = GREATEST(last_pull_cursor_seen, $2) WHERE id = $1", [deviceId, ack]);
  }
  return { changes, cursor, hasMore, snapshotRequired: false };
}

/** Hard-deletes every object of the account (tombstones too). The watermark moves to the account's cursor so older cursors need a snapshot. */
export async function eraseAccountData(pool: Pool, accountId: string, now: Date): Promise<number> {
  const client = await pool.connect();
  try {
    await client.query("BEGIN");
    await client.query("INSERT INTO sync_state (account_id) VALUES ($1) ON CONFLICT DO NOTHING", [accountId]);
    await client.query("SELECT 1 FROM sync_state WHERE account_id = $1 FOR UPDATE", [accountId]);
    const n = (await client.query("DELETE FROM sync_objects WHERE account_id = $1", [accountId])).rowCount ?? 0;
    await client.query(
      `UPDATE sync_state SET object_count = 0, bytes_stored = 0, compacted_through_seq = next_seq - 1, keyring = NULL,
         frozen_at = NULL, frozen_until = NULL, export_until = NULL, erased_at = $2 WHERE account_id = $1`,
      [accountId, now],
    );
    await client.query("COMMIT");
    return n;
  } catch (e) {
    await client.query("ROLLBACK").catch(() => {});
    throw e;
  } finally {
    client.release();
  }
}
