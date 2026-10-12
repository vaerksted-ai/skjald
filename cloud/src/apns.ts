import { createPrivateKey, createSign, type KeyObject } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import http2 from "node:http2";

/** APNs token-based provider auth over HTTP/2. No transcript, title or outcome text ever passes through here. */
export interface ApnsSettings {
  keyP8: string; // PEM text, or a path to the .p8 file
  keyId: string;
  teamId: string;
  topic: string;
  /** Tests only: one URL for both environments, e.g. http://127.0.0.1:port (cleartext h2c). */
  baseUrlOverride?: string;
}

export type ApnsEnvironment = "development" | "production";
export interface ApnsResult {
  ok: boolean;
  status: number;
  reason?: string;
}

const HOSTS: Record<ApnsEnvironment, string> = {
  production: "https://api.push.apple.com",
  development: "https://api.sandbox.push.apple.com",
};
const JWT_TTL_MS = 50 * 60 * 1000; // Apple wants a refresh between 20 and 60 minutes
const REQUEST_TIMEOUT_MS = 10_000;

const b64url = (b: Buffer | string) => Buffer.from(b).toString("base64url");

export function loadKey(keyP8: string): KeyObject {
  const text = keyP8.includes("BEGIN") ? keyP8.replace(/\\n/g, "\n") : existsSync(keyP8) ? readFileSync(keyP8, "utf8") : keyP8;
  return createPrivateKey(text);
}

/** ES256 JWT: header {alg, kid}, claims {iss: team, iat}. dsaEncoding ieee-p1363 gives the raw r||s JOSE wants. */
export function signJwt(key: KeyObject, keyId: string, teamId: string, nowMs = Date.now()): string {
  const input = `${b64url(JSON.stringify({ alg: "ES256", kid: keyId }))}.${b64url(JSON.stringify({ iss: teamId, iat: Math.floor(nowMs / 1000) }))}`;
  const sig = createSign("SHA256").update(input).sign({ key, dsaEncoding: "ieee-p1363" });
  return `${input}.${b64url(sig)}`;
}

export class ApnsClient {
  private key: KeyObject;
  private jwt: { token: string; at: number } | null = null;
  private sessions = new Map<string, http2.ClientHttp2Session>();

  constructor(private s: ApnsSettings, private now: () => number = Date.now) {
    this.key = loadKey(s.keyP8);
  }

  private token(): string {
    const t = this.now();
    if (!this.jwt || t - this.jwt.at > JWT_TTL_MS) this.jwt = { token: signJwt(this.key, this.s.keyId, this.s.teamId, t), at: t };
    return this.jwt.token;
  }

  private session(origin: string): http2.ClientHttp2Session {
    const cur = this.sessions.get(origin);
    if (cur && !cur.closed && !cur.destroyed) return cur;
    const s = http2.connect(origin);
    s.on("error", () => this.sessions.delete(origin));
    s.on("close", () => this.sessions.delete(origin));
    s.unref(); // an idle connection must not keep the process alive
    this.sessions.set(origin, s);
    return s;
  }

  /** Sends one notification. Never throws: network trouble is `{ok:false, status:0}`. */
  send(deviceToken: string, environment: ApnsEnvironment, payload: unknown, pushType: "alert" | "background" = "alert"): Promise<ApnsResult> {
    const origin = this.s.baseUrlOverride ?? HOSTS[environment];
    return new Promise((resolve) => {
      let done = false;
      const finish = (r: ApnsResult) => {
        if (done) return;
        done = true;
        resolve(r);
      };
      try {
        const req = this.session(origin).request({
          ":method": "POST",
          ":path": `/3/device/${encodeURIComponent(deviceToken)}`,
          authorization: `bearer ${this.token()}`,
          "apns-topic": this.s.topic,
          "apns-push-type": pushType,
          "apns-priority": pushType === "alert" ? "10" : "5",
          "content-type": "application/json",
        });
        let status = 0;
        let body = "";
        req.setTimeout(REQUEST_TIMEOUT_MS, () => {
          req.close(http2.constants.NGHTTP2_CANCEL);
          finish({ ok: false, status: 0, reason: "timeout" });
        });
        req.on("response", (h) => (status = Number(h[":status"] ?? 0)));
        req.setEncoding("utf8");
        req.on("data", (d: string) => (body += d));
        req.on("end", () => {
          let reason: string | undefined;
          try {
            reason = (JSON.parse(body) as { reason?: string }).reason;
          } catch {
            /* empty body on success */
          }
          finish({ ok: status === 200, status, reason });
        });
        req.on("error", () => finish({ ok: false, status: 0, reason: "network_error" }));
        req.end(JSON.stringify(payload));
      } catch {
        finish({ ok: false, status: 0, reason: "network_error" });
      }
    });
  }

  close(): void {
    for (const s of this.sessions.values()) s.close();
    this.sessions.clear();
  }
}

/** APNs says the token is dead: delete it. */
export const isDeadToken = (r: ApnsResult) => r.status === 410 || (r.status === 400 && r.reason === "BadDeviceToken") || r.reason === "Unregistered" || r.reason === "DeviceTokenNotForTopic";
