import { z } from "zod";
import { recordAppleTopup } from "../appleTopup.js";
import type { App, Ctx } from "../context.js";
import { InvalidTransaction } from "../entitlements.js";
import { log } from "../log.js";
import { bindTransaction } from "../subscriptions.js";
import { loadTiers, productTierId, standing, tierView } from "../tiers.js";

const EntitlementBody = z.object({ signedTransaction: z.string().min(10).max(20000) });

/** S2 billing: GET /v1/me, PUT /v1/entitlements/apple. Registered after the auth middleware. */
export function registerBillingRoutes(app: App, ctx: Ctx): void {
  const { pool, cfg, now } = ctx;

  app.get("/v1/me", async (c) => {
    const accountId = c.get("accountId");
    if (!accountId) return c.json({ error: "Static API keys have no account" }, 403);
    const acc = await pool.query("SELECT id, email, app_account_token FROM accounts WHERE id = $1", [accountId]);
    if (!acc.rows[0]) return c.json({ error: "Unauthorized" }, 401);
    const st = await standing(pool, cfg, accountId, now());
    const sub = st.subscription;
    return c.json({
      account: { id: acc.rows[0].id, email: acc.rows[0].email ?? null, appAccountToken: acc.rows[0].app_account_token },
      tier: tierView(st.tier),
      subscription: sub ? { status: sub.status, expiresAt: sub.periodEnd.toISOString(), willRenew: sub.willRenew, source: sub.provider } : null,
      usage: { words: st.usedWords, limitWords: st.limitWords, topupWords: st.topupWords ?? 0, periodStart: st.periodStart?.toISOString() ?? null, periodEnd: st.periodEnd?.toISOString() ?? null },
      organization: st.organization ? { name: st.organization.name, contractEnd: st.organization.contractEnd?.toISOString() ?? null, billedBy: "organization" } : null,
      trial: st.trialWordsLeft === null ? null : { wordsLeft: st.trialWordsLeft },
    });
  });

  app.put("/v1/entitlements/apple", async (c) => {
    const accountId = c.get("accountId");
    if (!accountId) return c.json({ error: "Sign in to register a subscription" }, 403);
    const body = EntitlementBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {signedTransaction}" }, 400);
    if (!ctx.apple) return c.json({ error: "Apple verification is not configured on this server" }, 503);
    let tx;
    try {
      tx = await ctx.apple.verify(body.data.signedTransaction);
    } catch (e) {
      if (!(e instanceof InvalidTransaction)) log("error", "apple_verify_error", { rid: c.get("requestId") });
      return c.json({ error: "Invalid transaction" }, 422);
    }
    const tiers = await loadTiers(pool);
    const tierId = productTierId(cfg, tx.productId);
    if (tx.bundleId !== cfg.APPLE_BUNDLE_ID || !tierId || !tiers.has(tierId)) return c.json({ error: "Transaction is for another app or product" }, 422);
    const r = await bindTransaction(pool, cfg, accountId, tx, now());
    if (!r.ok) {
      if (r.reason === "already_subscribed") return c.json({ error: "This account already has an active Skjald Cloud plan. Cancel it first (App Store subscriptions in Settings on your device, card plans in the billing page), then subscribe again.", code: "already_subscribed" }, 409);
      return c.json({ error: r.reason === "token_mismatch" ? "This purchase was made by another account" : "This subscription is already used by another account" }, 409);
    }
    const s = r.subscription;
    const t = s.tierId ? tiers.get(s.tierId) ?? null : null;
    return c.json({ tier: tierView(t), status: s.status, expiresAt: s.periodEnd.toISOString(), willRenew: s.willRenew }, 200);
  });

  // The iPhone's top-up: a verified App Store consumable becomes hours on the balance (see appleTopup.ts). The app finishes the
  // purchase only after a 200 here, so a failure leaves it for the next launch to send again.
  app.put("/v1/topups/apple", async (c) => {
    const accountId = c.get("accountId");
    if (!accountId) return c.json({ error: "Sign in to add hours" }, 403);
    const body = EntitlementBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {signedTransaction}" }, 400);
    if (!ctx.apple) return c.json({ error: "Apple verification is not configured on this server" }, 503);
    let tx;
    try {
      tx = await ctx.apple.verify(body.data.signedTransaction);
    } catch (e) {
      if (!(e instanceof InvalidTransaction)) log("error", "apple_verify_error", { rid: c.get("requestId") });
      return c.json({ error: "Invalid transaction" }, 422);
    }
    const r = await recordAppleTopup(pool, cfg, accountId, tx);
    if (!r.ok) {
      if (r.reason === "token_mismatch" || r.reason === "bound_elsewhere") return c.json({ error: "This purchase was made by another account" }, 409);
      return c.json({ error: r.reason === "revoked" ? "This purchase was refunded" : "Transaction is for another app or product" }, 422);
    }
    const st = await standing(pool, cfg, accountId, now());
    return c.json({ hours: r.hours, credited: r.credited, topupWords: st.topupWords ?? 0 }, 200);
  });
}
