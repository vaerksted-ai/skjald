import { isProductionLike, type Config } from "./config.js";
import { log } from "./log.js";

/** Sends the one-time sign-in code. Implementations must never log the code outside dev mode. */
export interface Mailer {
  sendLoginCode(to: string, code: string, ttlMinutes: number): Promise<void>;
}

/** True only for local testing: DEV_LOGIN=1 and not production-like (NODE_ENV is normalised: "Production", " production ", "prod" or an empty value all count as production). */
export const isDevMode = (cfg: Config) => cfg.DEV_LOGIN === "1" && !isProductionLike(cfg.NODE_ENV);

/**
 * May developer sign-in and code printing be used for this address? Never in production. With no allowlist only on
 * NODE_ENV=development (a laptop); on a staging host only for the addresses in DEV_LOGIN_EMAILS.
 */
export function devAllows(cfg: Config, email: string): boolean {
  if (!isDevMode(cfg)) return false;
  const list = cfg.DEV_LOGIN_EMAILS.split(",").map((s) => s.trim().toLowerCase()).filter(Boolean);
  if (list.length === 0) return cfg.NODE_ENV === "development";
  return list.includes(email.trim().toLowerCase());
}

/** No mail provider: in dev mode the code is printed to the log, otherwise nothing is sent and nothing secret is logged. */
export class ConsoleMailer implements Mailer {
  constructor(private cfg: Config) {}
  async sendLoginCode(to: string, code: string): Promise<void> {
    if (devAllows(this.cfg, to)) log("info", "dev_login_code", { to, code });
    else log("warn", "mail_not_configured", {});
  }
}

/** Resend over plain fetch. Needs RESEND_API_KEY and a MAIL_FROM on a domain verified in Resend. */
export class ResendMailer implements Mailer {
  constructor(private apiKey: string, private from: string, private fetchImpl: typeof fetch = fetch) {}
  async sendLoginCode(to: string, code: string, ttlMinutes: number): Promise<void> {
    const res = await this.fetchImpl("https://api.resend.com/emails", {
      method: "POST",
      headers: { authorization: `Bearer ${this.apiKey}`, "content-type": "application/json" },
      body: JSON.stringify({
        from: this.from,
        to: [to],
        subject: "Your Skjald sign-in code",
        text: `Your Skjald sign-in code is ${code}\n\nIt works for ${ttlMinutes} minutes. If you did not ask for it, ignore this message.`,
      }),
    });
    if (!res.ok) throw new Error(`resend_http_${res.status}`);
  }
}

export function defaultMailer(cfg: Config): Mailer {
  return cfg.RESEND_API_KEY ? new ResendMailer(cfg.RESEND_API_KEY, cfg.MAIL_FROM) : new ConsoleMailer(cfg);
}
