import type { CloudFeature, PlanService, PlanState, StartOutcome } from './planService';
import { entitlementErrorCopy, isEntitlementConflict, purchaseTokenFor } from '@/lib/cloudState';
import { cloudService, errorMessage } from './cloudService';
import { FREE_PLAN } from './planState';
import { CLOUD_PRODUCT_IDS, productForTier, offersFromStore } from '@/lib/cloudTiers';
import { storeKitService, type PurchaseState, type StoreEntitlement } from './storeKitService';

/**
 * The plan from the App Store: Skjald Cloud is an auto-renewing subscription,
 * and the plan is Cloud exactly while StoreKit reports a verified, active
 * entitlement for `SKJALD_CLOUD_PRODUCT_ID`. iOS only (iPhone and iPad); see
 * `planServiceFor`.
 *
 * This is purchase plumbing and nothing more. There is no Cloud service behind
 * it: nothing syncs, no larger model exists, and no words are metered, so
 * `wordsUsedThisCycle` is null. The switches below are local preferences that
 * change nothing yet; Plan says so. The entitlement is checked on the device
 * only (StoreKit 2's JWS verification): a refund or revocation is seen when
 * StoreKit reports it, which is while the app runs.
 */

/**
 * The App Store product id of the monthly Skjald Cloud subscription, as created in
 * App Store Connect ("Skjald Monthly Subscription"). It is a string, not a number, and it
 * must match `Skjald.storekit` (frontend/src-tauri/gen/apple) for local
 * testing. It is the only place the id appears in the app.
 */
export const SKJALD_CLOUD_PRODUCT_ID = '3002';

const PREFS_KEY = 'skjald.cloud.prefs';

/** The switches on Plan. Local preferences: no service reads them yet. */
export interface CloudPrefs {
  features: Record<CloudFeature, boolean>;
  capAtLimit: boolean;
}

const DEFAULT_PREFS: CloudPrefs = { features: { sync: true, model: true }, capAtLimit: true };

/** The local calendar day (`YYYY-MM-DD`) of an ISO 8601 instant; null for anything else. */
export function localDay(iso: string | undefined): string | null {
  if (!iso) return null;
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return null;
  const month = String(at.getMonth() + 1).padStart(2, '0');
  const day = String(at.getDate()).padStart(2, '0');
  return `${at.getFullYear()}-${month}-${day}`;
}

/**
 * Cloud iff `entitlements` holds an active entitlement for `productId`. Usage is
 * unknown (null), the renewal day is when the paid period ends, and
 * `autoRenews` says whether it continues after that.
 */
export function planFromEntitlements(
  entitlements: readonly StoreEntitlement[],
  productId: string | readonly string[],
  prefs: CloudPrefs,
): PlanState {
  const ids = typeof productId === 'string' ? [productId] : productId;
  const entitlement = entitlements.find((e) => ids.includes(e.productId));
  if (!entitlement) return FREE_PLAN;
  return {
    plan: 'cloud',
    features: prefs.features,
    capAtLimit: prefs.capAtLimit,
    wordsUsedThisCycle: null,
    renewsOn: localDay(entitlement.expiresAt),
    autoRenews: entitlement.willRenew,
  };
}

/** What the paywall does with a purchase result; unverified is a failure, not a plan. */
export function startOutcomeFor(state: PurchaseState): StartOutcome {
  switch (state) {
    case 'success':
      return 'started';
    case 'pending':
      return 'pending';
    case 'cancelled':
      return 'cancelled';
    case 'unverified':
      return 'unverified';
  }
}

function isPrefs(value: unknown): value is CloudPrefs {
  if (typeof value !== 'object' || value === null) return false;
  const v = value as Record<string, unknown>;
  const features = v.features as Record<string, unknown> | null | undefined;
  return (
    typeof features === 'object' &&
    features !== null &&
    typeof features.sync === 'boolean' &&
    typeof features.model === 'boolean' &&
    typeof v.capAtLimit === 'boolean'
  );
}

export function readPrefs(): CloudPrefs {
  try {
    const raw = window.localStorage.getItem(PREFS_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : null;
    return isPrefs(parsed) ? parsed : DEFAULT_PREFS;
  } catch {
    return DEFAULT_PREFS;
  }
}

export function writePrefs(prefs: CloudPrefs): void {
  try {
    window.localStorage.setItem(PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // Storage can be blocked; the switches then last until the page reloads.
  }
}

type RegisterResult = 'ok' | 'conflict' | 'skipped' | 'failed';

/**
 * Gives the signed transaction (JWS) to the cloud core, which binds it to the signed-in account.
 * Best effort: no JWS or a failure here never breaks the purchase, the status simply says no
 * plan until it works (Restore purchases retries). A 409 (another account owns the transaction)
 * is reported as `conflict` so it can be said plainly. Skjald Cloud only.
 */
async function registerCloudEntitlement(signedTransaction: string | undefined): Promise<RegisterResult> {
  if (!signedTransaction) {
    console.warn('[plan] StoreKit gave no signed transaction; the cloud service cannot be told about the plan');
    return 'skipped';
  }
  try {
    await cloudService.registerEntitlement(signedTransaction);
    return 'ok';
  } catch (error) {
    console.warn('[plan] could not register the entitlement with the cloud service', error);
    return isEntitlementConflict(errorMessage(error)) ? 'conflict' : 'failed';
  }
}

/** The signed-in account's StoreKit token, or null (sign in first). */
async function accountToken(): Promise<string | null> {
  try {
    return purchaseTokenFor(await cloudService.status());
  } catch {
    return null;
  }
}

function unavailable(): Error {
  return new Error('In-App Purchase is not available on this device');
}

async function currentPlan(): Promise<PlanState> {
  const entitlements = await storeKitService.entitlements();
  if (!entitlements) throw unavailable();
  return planFromEntitlements(entitlements.active, CLOUD_PRODUCT_IDS, readPrefs());
}

export const storeKitPlanService: PlanService = {
  billing: 'app-store',

  getPlan: currentPlan,

  getOffer: async () => {
    try {
      const products = await storeKitService.products([SKJALD_CLOUD_PRODUCT_ID]);
      const product = products?.find((p) => p.id === SKJALD_CLOUD_PRODUCT_ID);
      return product ? { displayPrice: product.displayPrice } : null;
    } catch (error) {
      console.warn('[plan] could not read the price from the App Store', error);
      return null;
    }
  },

  getOffers: async () => {
    try {
      return offersFromStore((await storeKitService.products([...CLOUD_PRODUCT_IDS])) ?? []);
    } catch (error) {
      console.warn('[plan] could not read the plans from the App Store', error);
      return [];
    }
  },

  startCloud: async (tier) => {
    const product = productForTier(tier);
    if (!product) throw new Error(`Unknown plan: ${tier}`);
    // A purchase is tied to the account (appAccountToken): nobody signed in, nothing is bought.
    const token = await accountToken();
    if (!token) return { outcome: 'sign_in_required', plan: await currentPlan() };
    const purchase = await storeKitService.purchase(product.productId, token);
    if (!purchase) throw unavailable();
    let outcome = startOutcomeFor(purchase.state);
    if (purchase.state === 'success') {
      if ((await registerCloudEntitlement(purchase.signedTransaction)) === 'conflict') outcome = 'account_conflict';
      await cloudService.status().catch(() => null);
    }
    return { outcome, plan: await currentPlan() };
  },

  // In-App Purchase cannot be cancelled from inside the app: the system's
  // subscription sheet does it, and the plan is read again once it closes.
  cancelCloud: async () => {
    await storeKitService.manageSubscriptions();
    return currentPlan();
  },

  restorePurchases: async () => {
    const entitlements = await storeKitService.restore();
    if (!entitlements) throw unavailable();
    const active = entitlements.active.find((e) => CLOUD_PRODUCT_IDS.includes(e.productId));
    if (active && (await registerCloudEntitlement(active.signedTransaction)) === 'conflict') {
      throw new Error(entitlementErrorCopy('409'));
    }
    return planFromEntitlements(entitlements.active, CLOUD_PRODUCT_IDS, readPrefs());
  },

  onChange: (handler) => storeKitService.onEvent(handler),

  setFeature: async (key, on) => {
    const prefs = readPrefs();
    writePrefs({ ...prefs, features: { ...prefs.features, [key]: on } });
    return currentPlan();
  },

  setCapAtLimit: async (on) => {
    writePrefs({ ...readPrefs(), capAtLimit: on });
    return currentPlan();
  },
};
