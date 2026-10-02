import { deleteAccount, getAppleRefreshToken, revokeSession } from "../accounts.js";
import { buildAppleRevocation, decryptToken } from "../appleRevoke.js";
import type { App, Ctx } from "../context.js";
import { log } from "../log.js";

/** POST /v1/auth/logout, DELETE /v1/accounts/me. Registered after the auth middleware; static API keys have no account (403). */
export function registerAccountRoutes(app: App, ctx: Ctx): void {
  const { pool, cfg } = ctx;
  const revocation = buildAppleRevocation(cfg, ctx.appleTokens);
  const noAccount = { error: "This needs a signed-in account; a static API key has none" };

  app.post("/v1/auth/logout", async (c) => {
    if (!c.get("accountId")) return c.json(noAccount, 403);
    const token = c.req.header("authorization")?.replace(/^Bearer\s+/i, "").trim() ?? "";
    await revokeSession(pool, token);
    return c.body(null, 204);
  });

  app.delete("/v1/accounts/me", async (c) => {
    const id = c.get("accountId");
    if (!id) return c.json(noAccount, 403);
    // Revoke the Sign in with Apple grant BEFORE the row (and the stored token) goes. Best effort: the deletion always goes ahead.
    if (revocation.client && revocation.key) {
      try {
        const stored = await getAppleRefreshToken(pool, id);
        if (stored) {
          await revocation.client.revoke(decryptToken(revocation.key, stored));
          log("info", "apple_revoke_ok", { rid: c.get("requestId") });
        }
      } catch {
        log("warn", "apple_revoke_failed", { rid: c.get("requestId") });
      }
    }
    await deleteAccount(pool, cfg, id);
    return c.body(null, 204);
  });
}
