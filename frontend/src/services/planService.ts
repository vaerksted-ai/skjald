import { nextCycleStart } from '@/components/settings/plan';
import type { SettingsFlags } from '@/components/settings/model';

/**
 * The plan, as Settings > Plan and the paywall see it. The UI depends on this
 * interface only.
 *
 * There is NO Skjald Cloud service. `localDevPlanService` below is a dev-only
 * stand-in that keeps a pretend plan in localStorage: it does not sign in,
 * charge, sync or meter anything, and `planServiceFor` hands it out only while
 * the Skjald Cloud flag is on. A real implementation needs an account model,
 * billing and a metering service, none of which exist (and the archived
 * `backend/` must not be revived for them). Replacing this one service is the
 * only change the UI should need.
 */

export type PlanKind = 'free' | 'cloud';

/** The things Cloud does that Free does not, each with its own switch. */
export type CloudFeature = 'sync' | 'model';

export interface PlanState {
  plan: PlanKind;
  /** Which cloud features are on. Meaningful only on Cloud. */
  features: Record<CloudFeature, boolean>;
  /** "Stop at 100 000 words": on by default. */
  capAtLimit: boolean;
  /** Words of cloud work in this cycle. Only cloud work counts. */
  wordsUsedThisCycle: number;
  /** The day the cycle resets and the plan renews (`YYYY-MM-DD`); null on Free. */
  renewsOn: string | null;
}

export const FREE_PLAN: PlanState = {
  plan: 'free',
  features: { sync: false, model: false },
  capAtLimit: true,
  wordsUsedThisCycle: 0,
  renewsOn: null,
};

/** Every call resolves to the plan as it is afterwards. */
export interface PlanService {
  getPlan(): Promise<PlanState>;
  /** Free to Cloud, with both cloud features on. */
  startCloud(): Promise<PlanState>;
  /** Cloud to Free. Nothing on the device is touched. */
  cancelCloud(): Promise<PlanState>;
  setFeature(key: CloudFeature, on: boolean): Promise<PlanState>;
  setCapAtLimit(on: boolean): Promise<PlanState>;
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
    (v.renewsOn === null || typeof v.renewsOn === 'string')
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
  getPlan: async () => read(),

  startCloud: async () =>
    write({
      plan: 'cloud',
      features: { sync: true, model: true },
      capAtLimit: true,
      wordsUsedThisCycle: 0,
      renewsOn: nextCycleStart(new Date()),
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

/**
 * The plan service to use, or null while Skjald Cloud is off. This is the only
 * way to reach `localDevPlanService`, so with the flag off nothing can read or
 * write a pretend plan.
 */
export function planServiceFor(flags: Pick<SettingsFlags, 'skjaldCloud'>): PlanService | null {
  return flags.skjaldCloud ? localDevPlanService : null;
}
