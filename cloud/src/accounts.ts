import { createHmac, timingSafeEqual } from "node:crypto";
import { rm } from "node:fs/promises";
import path from "node:path";
import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import { hashToken, newToken } from "./auth.js";
import { appleSubHash } from "./tiers.js";
import type { AppleIdentity } from "./appleSignIn.js";
import type { GoogleIdentity } from "./googleSignIn.js";

export interface Account {
  id: string;
  email: string | null;
  appAccountToken: string;
}
type Row = { id: string; email: string | null; app_account_token: string };
const toAccount = (r: Row): Account => ({ id: r.id, email: r.email, appAccountToken: r.app_account_token });
const COLS = "id, email, app_account_token";

export const normalizeEmail = (e: string) => e.trim().toLowerCase();

async function once<T>(fn: () => Promise<T>): Promise<T> {
  try {
    return await fn();
  } catch (e) {
    if ((e as { code?: string }).code === "23505") return fn(); // lost a race on a unique key: the other side won, read it
    throw e;
  }
}

/** Account for an Apple sign-in: by Apple `sub`; else by a verified email (the SAME account as an email-code sign-in); else new. */
export function accountForApple(pool: Pool, id: AppleIdentity, now: Date): Promise<Account> {
  return once(async () => {
    const bySub = await pool.query<Row>(`SELECT ${COLS} FROM accounts WHERE apple_sub = $1`, [id.sub]);
    if (bySub.rows[0]) {
      await pool.query("UPDATE accounts SET last_seen_at = $2 WHERE id = $1", [bySub.rows[0].id, now]);
      return toAccount(bySub.rows[0]);
    }
    const email = id.emailVerified ? id.email : null;
    if (email) {
      // Link only an account that has no Apple identity yet.
      const linked = await pool.query<Row>(`UPDATE accounts SET apple_sub = $1, last_seen_at = $3 WHERE email = $2 AND apple_sub IS NULL RETURNING ${COLS}`, [id.sub, email, now]);
      if (linked.rows[0]) return toAccount(linked.rows[0]);
    }
    // The address is taken by an account tied to another Apple ID: do not take it over; this account gets no email.
    const taken = email ? (await pool.query("SELECT 1 FROM accounts WHERE email = $1", [email])).rowCount : 0;
    const created = await pool.query<Row>(`INSERT INTO accounts (email, apple_sub, created_at, last_seen_at) VALUES ($1,$2,$3,$3) RETURNING ${COLS}`, [taken ? null : email, id.sub, now]);
    return toAccount(created.rows[0]!);
  });
}

/** Account for a Google sign-in: by Google `sub`; else by a verified email (the SAME account as an email-code sign-in); else new. */
export function accountForGoogle(pool: Pool, id: GoogleIdentity, now: Date): Promise<Account> {
  return once(async () => {
    const bySub = await pool.query<Row>(`SELECT ${COLS} FROM accounts WHERE google_sub = $1`, [id.sub]);
    if (bySub.rows[0]) {
      await pool.query("UPDATE accounts SET last_seen_at = $2 WHERE id = $1", [bySub.rows[0].id, now]);
      return toAccount(bySub.rows[0]);
    }
    const email = id.emailVerified ? id.email : null;
    if (email) {
      // Link only an account that has no Google identity yet.
      const linked = await pool.query<Row>(`UPDATE accounts SET google_sub = $1, last_seen_at = $3 WHERE email = $2 AND google_sub IS NULL RETURNING ${COLS}`, [id.sub, email, now]);
      if (linked.rows[0]) return toAccount(linked.rows[0]);
    }
    // The address is taken by an account tied to another Google identity: do not take it over; this account gets no email.
    const taken = email ? (await pool.query("SELECT 1 FROM accounts WHERE email = $1", [email])).rowCount : 0;
    const created = await pool.query<Row>(`INSERT INTO accounts (email, google_sub, created_at, last_seen_at) VALUES ($1,$2,$3,$3) RETURNING ${COLS}`, [taken ? null : email, id.sub, now]);
    return toAccount(created.rows[0]!);
  });
}

export function accountForEmail(pool: Pool, emailRaw: string, now: Date): Promise<Account> {
  const email = normalizeEmail(emailRaw);
  return once(async () => {
    const r = await pool.query<Row>(
      `INSERT INTO accounts (email, created_at, last_seen_at) VALUES ($1,$2,$2) ON CONFLICT (email) DO UPDATE SET last_seen_at = EXCLUDED.last_seen_at RETURNING ${COLS}`,
      [email, now],
    );
    return toAccount(r.rows[0]!);
  });
}

export async function createSession(pool: Pool, cfg: Config, accountId: string, s: { platform: string; appVersion: string; deviceName?: string | null }, now: Date): Promise<string> {
  const token = newToken();
  const exp = new Date(now.getTime() + cfg.SESSION_DAYS * 86400_000);
  await pool.query(
    "INSERT INTO sessions (token_hash, account_id, platform, app_version, device_name, created_at, last_used_at, expires_at) VALUES ($1,$2,$3,$4,$5,$6,$6,$7)",
    [hashToken(token), accountId, s.platform, s.appVersion, s.deviceName ?? null, now, exp],
  );
  return token;
}

export const revokeSession = (pool: Pool, token: string) => pool.query("DELETE FROM sessions WHERE token_hash = $1", [hashToken(token)]);

/** Keyed hash of a one-time code, bound to the address. Only this is stored. */
export const codeHash = (cfg: Config, email: string, code: string) => createHmac("sha256", cfg.IP_HASH_SALT).update(`${email}|${code}`).digest("hex");
export const hashesEqual = (a: string, b: string) => a.length === b.length && timingSafeEqual(Buffer.from(a), Buffer.from(b));

/** Erases the account: job audio on disk first, then the row (jobs, sessions, devices, push tokens, subscriptions, usage cascade from it). */
export async function setAppleRefreshToken(pool: Pool, accountId: string, enc: string): Promise<void> {
  await pool.query("UPDATE accounts SET apple_refresh_token_enc = $2 WHERE id = $1", [accountId, enc]);
}

export async function getAppleRefreshToken(pool: Pool, accountId: string): Promise<string | null> {
  const { rows } = await pool.query<{ t: string | null }>("SELECT apple_refresh_token_enc AS t FROM accounts WHERE id = $1", [accountId]);
  return rows[0]?.t ?? null;
}

export async function deleteAccount(pool: Pool, cfg: Config, accountId: string): Promise<void> {
  // The trial is once per Apple account: deleting the account does not give it back, so keep the trial words used under a hash of the Apple id.
  const apple = (await pool.query<{ apple_sub: string | null }>("SELECT apple_sub FROM accounts WHERE id = $1", [accountId])).rows[0]?.apple_sub;
  if (apple) {
    await pool.query(
      `INSERT INTO trial_spent (apple_sub_hash, words)
       SELECT $2::text, sum(words) FROM usage_words WHERE account_id = $1 AND on_trial HAVING sum(words) > 0
       ON CONFLICT (apple_sub_hash) DO UPDATE SET words = trial_spent.words + EXCLUDED.words`,
      [accountId, appleSubHash(apple)],
    );
  }
  const { rows } = await pool.query<{ id: string }>("SELECT id FROM jobs WHERE account_id = $1", [accountId]);
  for (const r of rows) await rm(path.join(cfg.DATA_DIR, r.id), { recursive: true, force: true });
  await pool.query("DELETE FROM rate_events WHERE key LIKE $1", [`%:${accountId}`]);
  await pool.query("DELETE FROM accounts WHERE id = $1", [accountId]);
  // A job created between the select and the delete cannot exist: its row cascades, and its dir is swept by the retention sweeper.
}
