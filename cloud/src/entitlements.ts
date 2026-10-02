import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { Environment, SignedDataVerifier } from "@apple/app-store-server-library";
import type { Config } from "./config.js";
import type { Pool } from "./db.js";

/** What the service needs from a verified StoreKit 2 transaction. */
export interface VerifiedTransaction {
  originalTransactionId: string;
  productId: string;
  bundleId: string;
  environment: "Sandbox" | "Production";
  /** Subscription expiry; null only for a non-expiring product. */
  expiresAt: Date | null;
  originalPurchaseDate: Date;
  revoked: boolean;
}

export class InvalidTransaction extends Error {}

/** Behind an interface so tests inject a fake: real verification needs a real Apple-signed transaction. */
export interface AppleVerifier {
  verify(signedTransaction: string): Promise<VerifiedTransaction>;
}

/**
 * Real verifier over `@apple/app-store-server-library`. UNVERIFIED against a real transaction in this repo's tests
 * (see docs/contract-v2.md, "Testing Apple verification"). Production and sandbox are separate verifiers because the
 * library checks the environment; a Production build under App Review or TestFlight sends sandbox transactions.
 */
export class AppleSignedDataVerifier implements AppleVerifier {
  private verifiers: Array<{ env: "Sandbox" | "Production"; v: SignedDataVerifier }> = [];

  constructor(cfg: Config) {
    const dir = cfg.APPLE_ROOT_CERTS_DIR;
    if (!dir) throw new Error("APPLE_ROOT_CERTS_DIR is not set");
    const roots = readdirSync(dir)
      .filter((f) => /\.(cer|der|crt)$/i.test(f))
      .map((f) => readFileSync(path.join(dir, f)));
    if (!roots.length) throw new Error(`No .cer files in ${dir}`);
    const online = cfg.APPLE_ONLINE_CHECKS === "true";
    if (cfg.APPLE_APP_ID) this.verifiers.push({ env: "Production", v: new SignedDataVerifier(roots, online, Environment.PRODUCTION, cfg.APPLE_BUNDLE_ID, cfg.APPLE_APP_ID) });
    if (cfg.APPLE_ALLOW_SANDBOX === "true") this.verifiers.push({ env: "Sandbox", v: new SignedDataVerifier(roots, online, Environment.SANDBOX, cfg.APPLE_BUNDLE_ID) });
    if (!this.verifiers.length) throw new Error("Neither APPLE_APP_ID (production) nor APPLE_ALLOW_SANDBOX is set: nothing could verify");
  }

  async verify(signed: string): Promise<VerifiedTransaction> {
    for (const { env, v } of this.verifiers) {
      let tx;
      try {
        tx = await v.verifyAndDecodeTransaction(signed);
      } catch {
        continue; // wrong environment, bad signature or chain: try the next, then fail generically (never log the payload)
      }
      if (!tx.originalTransactionId || !tx.productId || !tx.bundleId || !tx.originalPurchaseDate) throw new InvalidTransaction("Incomplete transaction");
      return {
        originalTransactionId: tx.originalTransactionId,
        productId: tx.productId,
        bundleId: tx.bundleId,
        environment: env,
        expiresAt: tx.expiresDate ? new Date(tx.expiresDate) : null,
        originalPurchaseDate: new Date(tx.originalPurchaseDate),
        revoked: !!tx.revocationDate,
      };
    }
    throw new InvalidTransaction("Transaction could not be verified");
  }
}

export const hashTransactionId = (id: string) => createHash("sha256").update(`apple:${id}`).digest("hex");

export type BindResult = { ok: true; plan: "cloud" | "none"; expiresAt: string | null } | { ok: false; reason: "bound_elsewhere" };

/** Binds (or refreshes) the install's subscription. The unique hash makes "already bound to another install" a 409. */
export async function bindEntitlement(pool: Pool, installId: string, tx: VerifiedTransaction, now = new Date()): Promise<BindResult> {
  const hash = hashTransactionId(tx.originalTransactionId);
  try {
    await pool.query(
      `INSERT INTO entitlements (install_id, original_tx_hash, product_id, environment, period_anchor, expires_at, revoked)
       VALUES ($1,$2,$3,$4,$5,$6,$7)
       ON CONFLICT (install_id) DO UPDATE SET original_tx_hash = $2, product_id = $3, environment = $4,
         period_anchor = $5, expires_at = $6, revoked = $7, updated_at = now()`,
      [installId, hash, tx.productId, tx.environment, tx.originalPurchaseDate, tx.expiresAt, tx.revoked],
    );
  } catch (e) {
    if ((e as { code?: string }).code === "23505") return { ok: false, reason: "bound_elsewhere" };
    throw e;
  }
  const active = !tx.revoked && (tx.expiresAt === null || tx.expiresAt > now);
  return { ok: true, plan: active ? "cloud" : "none", expiresAt: tx.expiresAt ? tx.expiresAt.toISOString() : null };
}
