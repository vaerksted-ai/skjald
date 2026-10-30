import { nextCycleStart } from '@/components/settings/plan';
import type { SettingsFlags } from '@/components/settings/model';
import { deviceKindNow, type DeviceKind } from '@/hooks/usePlatform';
import { FREE_PLAN, type CloudFeature, type PlanKind, type PlanState } from './planState';
import { offersWithoutPrices, type TierOffer } from '@/lib/cloudTiers';
import { cardPlanService } from './cardPlanService';
import { storeKitPlanService } from './storeKitPlanService';

export { FREE_PLAN };
export type { CloudFeature, PlanKind, PlanState };

/**
 * The plan, as Settings > Plan and the paywall see it. The UI depends on this
 * interface only.
 *
 * There is NO Skjald Cloud service. Two implementations exist, and
 * `planServiceFor` hands one out only while the Skjald Cloud flag is on:
 * - `storeKitPlanService` (iPhone and iPad): the plan is the App Store
 *   subscription. Purchase plumbing only; nothing syncs and nothing is metered.
 * - `localDevPlanService` below (everywhere else): a dev-only stand-in that
 *   keeps a pretend plan in localStorage. It does not sign in, charge, sync or
 *   meter anything. The Mac app has no payment route at all.
 * A real Cloud needs an account model and a metering service, none of which
 * exist (and the archived `backend/` must not be revived for them).
 */

/**
 * Where the plan is bought: the App Store's In-App Purchase (iPhone and iPad), a card on Stripe's page in the browser
 * (Mac, Windows and Linux, through Skjald Cloud), or nowhere (the dev stand-in).
 */
export type BillingKind = 'app-store' | 'card' | 'local';

/** What the store sells the plan for. The price is the store's, in its own words and currency. */
export interface CloudOffer {
  /** The store's localized price for one month ("49,00 kr."). */
  displayPrice: string;
}

/**
 * How a start attempt ended. `pending`: waiting for approval (Ask to Buy), the
 * plan changes later. `cancelled`: the person backed out. `unverified`: the
 * store could not vouch for the purchase, so nothing started. `in_browser`: the payment page was opened in the browser; the plan starts here
 * when it is paid, and the app notices by itself. `sign_in_required`: nobody is
 * signed in to Skjald, so nothing was bought (a purchase is tied to the account).
 * `account_conflict`: the purchase belongs to another Skjald account.
 */
export type StartOutcome =
  | 'started'
  | 'pending'
  | 'in_browser'
  | 'cancelled'
  | 'unverified'
  | 'sign_in_required'
  | 'account_conflict';

/** Every call resolves to the plan as it is afterwards. */
export interface PlanService {
  readonly billing: BillingKind;
  getPlan(): Promise<PlanState>;
  /** The store's offer; null when there is no store (the dev stand-in) or it cannot be reached. */
  getOffer(): Promise<CloudOffer | null>;
  /** The plans on sale, in rank order. The store's own prices where it has them. A plan the store does not have is left out. */
  getOffers(): Promise<TierOffer[]>;
  /** Free to Cloud, on the named tier (the first plan when none is named), with both cloud features on. */
  startCloud(tier?: string): Promise<{ outcome: StartOutcome; plan: PlanState }>;
  /**
   * Cloud to Free. Nothing on the device is touched. Through the App Store this
   * cannot be done in the app: it opens the system's subscription management
   * and resolves to the plan once that closes.
   */
  cancelCloud(): Promise<PlanState>;
  setFeature(key: CloudFeature, on: boolean): Promise<PlanState>;
  setCapAtLimit(on: boolean): Promise<PlanState>;
  /** App Store only (App Review requires it): asks the store to resend this Apple ID's purchases. */
  restorePurchases?(): Promise<PlanState>;
  /** App Store only: calls `handler` when the plan may have changed outside the app; resolves to the unsubscribe. */
  onChange?(handler: () => void): Promise<() => void>;
}

const STORAGE_KEY = 'skjald.cloud.devPlan';

function isPlanState(value: unknown): value is PlanState {
  if (typeof value !== 'object' || value === null) return false;
  const v = value as Record<string, unknown>;
  const features = v.features as Record<string, unknown> | null | undefined;
  return (
    (v.plan === 'free' || v.plan === 'cloud') &&
    typeof features === 'object' &&
    features !== null &&
    typeof features.sync === 'boolean' &&
    typeof features.model === 'boolean' &&
    typeof v.capAtLimit === 'boolean' &&
    typeof v.wordsUsedThisCycle === 'number' &&
    (v.renewsOn === null || typeof v.renewsOn === 'string') &&
    typeof v.autoRenews === 'boolean'
  );
}

function read(): PlanState {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : null;
    return isPlanState(parsed) ? parsed : FREE_PLAN;
  } catch {
    return FREE_PLAN;
  }
}

function write(state: PlanState): PlanState {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
  } catch {
    // Storage can be blocked; the plan then lasts until the page reloads.
  }
  return state;
}

/**
 * Dev-only stand-in (see the header). Usage never moves by itself: to see the
 * 80% note, edit `wordsUsedThisCycle` in localStorage under `skjald.cloud.devPlan`.
 */
const localDevPlanService: PlanService = {
  billing: 'local',

  getPlan: async () => read(),

  getOffer: async () => null,

  getOffers: async () => offersWithoutPrices(),

  startCloud: async () => ({
    outcome: 'started',
    plan: write({
      plan: 'cloud',
      features: { sync: true, model: true },
      capAtLimit: true,
      wordsUsedThisCycle: 0,
      renewsOn: nextCycleStart(new Date()),
      autoRenews: true,
    }),
  }),

  cancelCloud: async () => write(FREE_PLAN),

  setFeature: async (key, on) => {
    const state = read();
    return state.plan === 'cloud' ? write({ ...state, features: { ...state.features, [key]: on } }) : state;
  },

  setCapAtLimit: async (on) => {
    const state = read();
    return state.plan === 'cloud' ? write({ ...state, capAtLimit: on }) : state;
  },
};

/** Where the app is running, as far as choosing a plan service goes. */
export interface PlanEnvironment {
  device: DeviceKind;
  /** Inside the Tauri app, not a browser (`pnpm run dev`, or the phone shell forced on in one). */
  native: boolean;
}

export function planEnvironmentNow(): PlanEnvironment {
  return {
    device: deviceKindNow(),
    native: typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window,
  };
}

/** The App Store on iPhone and iPad; a card (Stripe, in the browser) on the Mac and other desktops; the stand-in in a plain browser. */
export function billingFor(env: PlanEnvironment): BillingKind {
  if (!env.native) return 'local';
  return env.device === 'iphone' || env.device === 'ipad' ? 'app-store' : 'card';
}

/**
 * The plan service to use, or null while Skjald Cloud is off. This is the only
 * way to reach either service, so with the flag off nothing can read or write a
 * pretend plan and nothing calls StoreKit.
 */
export function planServiceFor(flags: Pick<SettingsFlags, 'skjaldCloud'>, env: PlanEnvironment): PlanService | null {
  if (!flags.skjaldCloud) return null;
  const billing = billingFor(env);
  return billing === 'app-store' ? storeKitPlanService : billing === 'card' ? cardPlanService : localDevPlanService;
}
