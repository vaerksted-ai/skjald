import type { Pool } from "./db.js";
import { log } from "./log.js";
import { pushTotal } from "./metrics.js";
import { ApnsClient, isDeadToken, type ApnsEnvironment, type ApnsSettings } from "./apns.js";

const MAX_DEVICES = 5;

let override: { settings: ApnsSettings | null } | undefined; // tests
let cached: { sig: string; client: ApnsClient | null } | undefined;
let loggedDisabled = false;

/** Tests: inject settings (or null for "not configured"); undefined restores reading the environment. */
export function setPushSettingsForTest(s: ApnsSettings | null | undefined): void {
  cached?.client?.close();
  cached = undefined;
  loggedDisabled = false;
  override = s === undefined ? undefined : { settings: s };
}

function settingsFromEnv(env: NodeJS.ProcessEnv = process.env): ApnsSettings | null {
  const { APNS_KEY_P8: keyP8, APNS_KEY_ID: keyId, APNS_TEAM_ID: teamId } = env;
  if (!keyP8 || !keyId || !teamId) return null;
  return { keyP8, keyId, teamId, topic: env.APNS_TOPIC || "skjald.vaerksted.ai.native" };
}

function client(): ApnsClient | null {
  const s = override ? override.settings : settingsFromEnv();
  const sig = s ? JSON.stringify(s) : "";
  if (cached && cached.sig === sig) return cached.client;
  cached?.client?.close();
  let c: ApnsClient | null = null;
  if (s) {
    try {
      c = new ApnsClient(s);
    } catch (e) {
      log("error", "push_key_invalid", { error: (e as Error).message });
    }
  }
  cached = { sig, client: c };
  return c;
}

/**
 * Owner: S5 (push). Called by the worker when a job reaches `done`, `failed` or `cancelled`.
 * Sends one APNs notification to the account's iOS devices when APNs is configured; otherwise a no-op.
 * Never throws and never blocks the worker for long. The payload carries no transcript, title or outcome text.
 */
export async function notifyJobFinished(pool: Pool, job: { id: string; accountId: string | null }, status: "done" | "failed" | "cancelled"): Promise<void> {
  try {
    if (status === "cancelled" || !job.accountId) return;
    const apns = client();
    if (!apns) {
      if (!loggedDisabled) {
        loggedDisabled = true;
        log("info", "push_disabled", { reason: "APNs is not configured" });
      }
      pushTotal.inc({ result: "skipped" });
      return;
    }
    const { rows } = await pool.query<{ token: string; environment: ApnsEnvironment }>(
      "SELECT token, environment FROM push_tokens WHERE account_id = $1 AND platform = 'ios' ORDER BY coalesce(last_used_at, created_at) DESC LIMIT $2",
      [job.accountId, MAX_DEVICES],
    );
    if (!rows.length) {
      pushTotal.inc({ result: "skipped" });
      return;
    }
    const title = status === "done" ? "Your meeting is ready" : "Your meeting could not be written up";
    const payload = { aps: { alert: { title }, "content-available": 1 }, jobId: job.id };
    await Promise.all(
      rows.map(async (r) => {
        const res = await apns.send(r.token, r.environment, payload);
        if (res.ok) {
          pushTotal.inc({ result: "sent" });
          log("info", "push_sent", { jobId: job.id, status });
          await pool.query("UPDATE push_tokens SET last_used_at = now() WHERE token = $1", [r.token]).catch(() => {});
        } else if (isDeadToken(res)) {
          pushTotal.inc({ result: "invalid_token" });
          log("info", "push_failed", { jobId: job.id, httpStatus: res.status, reason: res.reason ?? null, tokenDeleted: true });
          await pool.query("DELETE FROM push_tokens WHERE token = $1", [r.token]).catch(() => {});
        } else {
          pushTotal.inc({ result: "failed" });
          log("warn", "push_failed", { jobId: job.id, httpStatus: res.status, reason: res.reason ?? null, tokenDeleted: false });
        }
      }),
    );
  } catch (e) {
    pushTotal.inc({ result: "failed" });
    log("warn", "push_failed", { jobId: job.id, error: (e as Error).message });
  }
}
