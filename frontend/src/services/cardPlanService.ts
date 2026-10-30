import { invoke } from '@tauri-apps/api/core';
import type { CloudStatus } from '@/lib/cloudState';
import { cloudService, errorMessage } from './cloudService';
import type { CloudFeature, PlanService, PlanState } from './planService';
import { FREE_PLAN } from './planState';
import { DEFAULT_CLOUD_TIER, offersWithCardPrices, offersWithoutPrices, type CardPrice } from '@/lib/cloudTiers';
import { localDay, readPrefs, writePrefs, type CloudPrefs } from './storeKitPlanService';

/**
 * The plan on the Mac, Windows and Linux: the Skjald Cloud account says what the person has, and a plan is bought by card on
 * Stripe's page in the browser (the iPhone uses the App Store, see `storeKitPlanService`). The app never sees a card: the
 * service makes the Checkout, Stripe tells the service when it is paid, and the app learns the plan by asking
 * `api_cloud_status` again, which it does when the window comes back to the front and every few seconds while a payment is
 * pending.
 *
 * The plan is Cloud exactly while the service reports a tier (it does so only for a subscription that gives access: active,
 * or in the grace period while a card is being retried).
 */

/** How long, and how often, to look again after the browser was opened for a payment. */
export const PAYMENT_POLL_MS = 3000;
export const PAYMENT_POLL_FOR_MS = 10 * 60 * 1000;

/** Cloud iff the account has a tier; the renewal day is when the paid period ends, `autoRenews` whether it goes on. */
export function planFromStatus(status: CloudStatus | null, prefs: CloudPrefs): PlanState {
  if (!status?.signedIn || !status.tier || !status.subscription) return FREE_PLAN;
  return {
    plan: 'cloud',
    features: prefs.features,
    capAtLimit: prefs.capAtLimit,
    wordsUsedThisCycle: status.usage?.words ?? null,
    renewsOn: localDay(status.subscription.expiresAt ?? undefined),
    autoRenews: status.subscription.willRenew,
  };
}

async function currentPlan(): Promise<PlanState> {
  return planFromStatus(await cloudService.status(), readPrefs());
}

/** Looks at the account until the plan appears (the payment went through), the time runs out or `stop` is called. */
function watchForPlan(handler: () => void): () => void {
  const started = Date.now();
  const timer = setInterval(async () => {
    if (Date.now() - started > PAYMENT_POLL_FOR_MS) return clearInterval(timer);
    const plan = await currentPlan().catch(() => FREE_PLAN);
    if (plan.plan === 'cloud') {
      clearInterval(timer);
      handler();
    }
  }, PAYMENT_POLL_MS);
  return () => clearInterval(timer);
}

const watchers = new Set<() => void>();
let stopWatching: (() => void) | null = null;

export const cardPlanService: PlanService = {
  billing: 'card',

  getPlan: currentPlan,

  // The price is the service's own (49 kr, VAT included): `priceLabel` quotes it.
  getOffer: async () => null,

  // The service reads each price from Stripe (VAT included); if it cannot, the plans are listed without one.
  getOffers: async () => {
    try {
      return offersWithCardPrices(await invoke<CardPrice[]>('api_cloud_prices'));
    } catch {
      return offersWithoutPrices();
    }
  },

  startCloud: async (tier) => {
    const status = await cloudService.status().catch(() => null);
    if (!status?.signedIn) return { outcome: 'sign_in_required', plan: FREE_PLAN };
    if (status.tier) return { outcome: 'started', plan: planFromStatus(status, readPrefs()) };
    try {
      await invoke('api_cloud_checkout', { tier: tier ?? DEFAULT_CLOUD_TIER });
    } catch (error) {
      throw new Error(errorMessage(error));
    }
    stopWatching?.();
    stopWatching = watchForPlan(() => watchers.forEach((handler) => handler()));
    return { outcome: 'in_browser', plan: FREE_PLAN };
  },

  // Cancelling is Stripe's page: the portal opens in the browser, and the plan is read again when the window returns.
  cancelCloud: async () => {
    await invoke('api_cloud_portal').catch((error) => {
      throw new Error(errorMessage(error));
    });
    return currentPlan();
  },

  // A card plan is recognised by the account, not by a store: coming back to the window is enough.
  onChange: async (handler) => {
    watchers.add(handler);
    const onFocus = () => handler();
    window.addEventListener('focus', onFocus);
    return () => {
      watchers.delete(handler);
      window.removeEventListener('focus', onFocus);
    };
  },

  setFeature: async (key: CloudFeature, on: boolean) => {
    const prefs = readPrefs();
    writePrefs({ ...prefs, features: { ...prefs.features, [key]: on } });
    return currentPlan();
  },

  setCapAtLimit: async (on: boolean) => {
    writePrefs({ ...readPrefs(), capAtLimit: on });
    return currentPlan();
  },
};
