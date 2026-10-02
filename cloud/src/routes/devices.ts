import { z } from "zod";
import type { App, Ctx } from "../context.js";

const Token = z.string().regex(/^[0-9a-fA-F]{32,200}$/, "token must be the hex device token").transform((t) => t.toLowerCase());
const PutBody = z.object({ platform: z.literal("ios"), token: Token, environment: z.enum(["development", "production"]) });
const DeleteBody = z.object({ token: Token });

/** PUT and DELETE /v1/devices/push. Registered after the auth middleware. Account sessions only (403 for a static key). */
export function registerDeviceRoutes(app: App, ctx: Ctx): void {
  app.put("/v1/devices/push", async (c) => {
    const accountId = c.get("accountId");
    if (!accountId) return c.json({ error: "Sign in to register for push", code: "account_required" }, 403);
    const body = PutBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: 'Send {platform: "ios", token, environment: "development"|"production"}' }, 400);
    // A device token belongs to one account at a time: the account that registers it takes it over.
    await ctx.pool.query(
      `INSERT INTO push_tokens (token, account_id, platform, environment) VALUES ($1,$2,$3,$4)
       ON CONFLICT (token) DO UPDATE SET account_id = $2, platform = $3, environment = $4`,
      [body.data.token, accountId, body.data.platform, body.data.environment],
    );
    return c.body(null, 204);
  });

  app.delete("/v1/devices/push", async (c) => {
    const accountId = c.get("accountId");
    if (!accountId) return c.json({ error: "Sign in to manage push", code: "account_required" }, 403);
    const body = DeleteBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {token}" }, 400);
    // Only this account's own token: someone else's is left alone, and the answer is the same either way.
    await ctx.pool.query("DELETE FROM push_tokens WHERE token = $1 AND account_id = $2", [body.data.token, accountId]);
    return c.body(null, 204);
  });
}
