import { createHash } from "node:crypto";
import { z } from "zod";
import type { App, Ctx } from "../context.js";
import { InvalidTransaction } from "../entitlements.js";
import { log } from "../log.js";
import { applyNotification } from "../subscriptions.js";

const Body = z.object({ signedPayload: z.string().min(10).max(100000) });

/**
 * S2 billing: POST /v1/apple/notifications (public: Apple calls it, verified by signature). Registered before the auth middleware.
 * 200 for every verified payload (Apple retries anything else); 400 only for a payload that does not verify; 500 on our own failure so Apple retries.
 */
export function registerAppleNotificationRoutes(app: App, ctx: Ctx): void {
  app.post("/v1/apple/notifications", async (c) => {
    const body = Body.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {signedPayload}" }, 400);
    if (!ctx.apple) return c.json({ error: "Apple verification is not configured on this server" }, 503);
    let n;
    try {
      n = await ctx.apple.verifyNotification(body.data.signedPayload);
    } catch (e) {
      if (!(e instanceof InvalidTransaction)) log("error", "apple_notification_verify_error", { rid: c.get("requestId") });
      return c.json({ error: "Invalid signature" }, 400);
    }
    try {
      const outcome = await applyNotification(ctx.pool, ctx.cfg, n, createHash("sha256").update(body.data.signedPayload).digest("hex"), ctx.now());
      log("info", "apple_notification", { type: n.type, subtype: n.subtype, outcome });
      return c.json({ ok: true }, 200);
    } catch (e) {
      log("error", "apple_notification_failed", { type: n.type, error: (e as Error).message });
      return c.json({ error: "Could not process, retry" }, 500);
    }
  });
}
