export type PlanKind = 'free' | 'cloud';

/** The things Cloud does that Free does not, each with its own switch. */
export type CloudFeature = 'sync' | 'model';

export interface PlanState {
  plan: PlanKind;
  /** Which cloud features are on. Meaningful only on Cloud. */
  features: Record<CloudFeature, boolean>;
  /** "Stop at 100 000 words": on by default. */
  capAtLimit: boolean;
  /**
   * Words of cloud work in this cycle. Only cloud work counts. Null when
   * nothing measures it (the App Store service: there is no metering), which is
   * not the same as 0: the UI then shows no meter and no 80% note.
   */
  wordsUsedThisCycle: number | null;
  /** The day the cycle resets and the plan renews or ends (`YYYY-MM-DD`); null on Free. */
  renewsOn: string | null;
  /** False once the plan was cancelled: it runs on until `renewsOn` and then ends. */
  autoRenews: boolean;
}

export const FREE_PLAN: PlanState = {
  plan: 'free',
  features: { sync: false, model: false },
  capAtLimit: true,
  wordsUsedThisCycle: 0,
  renewsOn: null,
  autoRenews: false,
};
