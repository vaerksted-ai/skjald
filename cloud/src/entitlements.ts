import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { Environment, SignedDataVerifier, type JWSTransactionDecodedPayload } from "@apple/app-store-server-library";
import type { Config } from "./config.js";

/** What the service needs from a verified StoreKit 2 transaction. */
export interface VerifiedTransaction {
  originalTransactionId: string;
  /** This purchase's own id. For a consumable it is what makes one purchase count once (every purchase has its own, unlike a subscription's renewals). */
  transactionId?: string;
  productId: string;
  bundleId: string;
  environment: "Sandbox" | "Production";
  /** Subscription expiry; null only for a non-expiring product. */
  expiresAt: Date | null;
  originalPurchaseDate: Date;
  revoked: boolean;
  /** This period's purchase (or renewal) date. Falls back to originalPurchaseDate. */
  purchaseDate?: Date;
  /** The UUID the app passed to StoreKit; it is the account's `app_account_token`. Absent for a purchase made without one. */
  appAccountToken?: string | null;
}

/** The renewal info of a notification (what Apple will do next). */
export interface VerifiedRenewal {
  /** autoRenewStatus === 1; null when Apple did not say. */
  willRenew: boolean | null;
  /** The product Apple will renew into. Differs from the transaction's product after a downgrade. */
  autoRenewProductId: string | null;
  gracePeriodExpiresDate: Date | null;
  isInBillingRetryPeriod: boolean | null;
}

/** A verified App Store Server Notification V2 with its nested transaction and renewal info already decoded. */
export interface VerifiedNotification {
  notificationUUID: string;
  type: string;
  subtype: string | null;
  signedDate: Date;
  environment: "Sandbox" | "Production";
  transaction: VerifiedTransaction | null;
  renewal: VerifiedRenewal | null;
}

export class InvalidTransaction extends Error {}

/** Behind an interface so tests inject a fake: real verification needs a real Apple-signed transaction or notification. */
export interface AppleVerifier {
  verify(signedTransaction: string): Promise<VerifiedTransaction>;
  /** Throws InvalidTransaction for a payload whose signature, chain, environment or bundle id does not check out. */
  verifyNotification(signedPayload: string): Promise<VerifiedNotification>;
}

const toTransaction = (tx: JWSTransactionDecodedPayload, env: "Sandbox" | "Production"): VerifiedTransaction => {
  if (!tx.originalTransactionId || !tx.productId || !tx.bundleId || !tx.originalPurchaseDate) throw new InvalidTransaction("Incomplete transaction");
  return {
    originalTransactionId: tx.originalTransactionId,
    transactionId: tx.transactionId,
    productId: tx.productId,
    bundleId: tx.bundleId,
    environment: env,
    expiresAt: tx.expiresDate ? new Date(tx.expiresDate) : null,
    originalPurchaseDate: new Date(tx.originalPurchaseDate),
    revoked: !!tx.revocationDate,
    purchaseDate: tx.purchaseDate ? new Date(tx.purchaseDate) : undefined,
    appAccountToken: tx.appAccountToken ? tx.appAccountToken.toLowerCase() : null,
  };
};

/**
 * Real verifier over `@apple/app-store-server-library`. UNVERIFIED against a real transaction or notification in this
 * repo's tests (see cloud/README.md, "Testing Apple verification"). Production and sandbox are separate verifiers because
 * the library checks the environment; a Production build under App Review or TestFlight sends sandbox transactions.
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
      return toTransaction(tx, env);
    }
    throw new InvalidTransaction("Transaction could not be verified");
  }

  async verifyNotification(signedPayload: string): Promise<VerifiedNotification> {
    for (const { env, v } of this.verifiers) {
      let n;
      try {
        n = await v.verifyAndDecodeNotification(signedPayload);
      } catch {
        continue;
      }
      if (!n.notificationUUID || !n.notificationType) throw new InvalidTransaction("Incomplete notification");
      let transaction: VerifiedTransaction | null = null;
      let renewal: VerifiedRenewal | null = null;
      try {
        if (n.data?.signedTransactionInfo) transaction = toTransaction(await v.verifyAndDecodeTransaction(n.data.signedTransactionInfo), env);
        if (n.data?.signedRenewalInfo) {
          const r = await v.verifyAndDecodeRenewalInfo(n.data.signedRenewalInfo);
          renewal = {
            willRenew: r.autoRenewStatus === undefined ? null : r.autoRenewStatus === 1,
            autoRenewProductId: r.autoRenewProductId ?? null,
            gracePeriodExpiresDate: r.gracePeriodExpiresDate ? new Date(r.gracePeriodExpiresDate) : null,
            isInBillingRetryPeriod: r.isInBillingRetryPeriod ?? null,
          };
        }
      } catch {
        throw new InvalidTransaction("Nested payload could not be verified");
      }
      return {
        notificationUUID: n.notificationUUID,
        type: String(n.notificationType),
        subtype: n.subtype ? String(n.subtype) : null,
        signedDate: new Date(n.signedDate ?? Date.now()),
        environment: env,
        transaction,
        renewal,
      };
    }
    throw new InvalidTransaction("Notification could not be verified");
  }
}

export const hashTransactionId = (id: string) => createHash("sha256").update(`apple:${id}`).digest("hex");
