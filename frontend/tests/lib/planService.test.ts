import { afterEach, beforeEach, describe, expect, test } from 'bun:test';

import {
  FREE_PLAN,
  billingFor,
  planServiceFor,
  type PlanEnvironment,
  type PlanService,
} from '../../src/services/planService';
import { storeKitPlanService } from '../../src/services/storeKitPlanService';

const desk: PlanEnvironment = { device: 'mac', native: true };
// The dev stand-in is for a plain browser (`pnpm run dev`); inside the app the Mac buys by card.
const browser: PlanEnvironment = { device: 'mac', native: false };

// The dev service reads `window.localStorage`; bun has neither, so give it a Map.
const store = new Map<string, string>();
const fakeWindow = {
  localStorage: {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, value: string) => void store.set(key, value),
  },
};

function service(): PlanService {
  const found = planServiceFor({ skjaldCloud: true }, browser);
  if (!found) throw new Error('flag on must give the dev service');
  return found;
}

beforeEach(() => {
  store.clear();
  Object.assign(globalThis, { window: fakeWindow });
});

afterEach(() => {
  Reflect.deleteProperty(globalThis, 'window');
});

describe('local dev plan service', () => {
  test('starts on Free', async () => {
    expect(await service().getPlan()).toEqual(FREE_PLAN);
  });

  test('starting Cloud turns both features on and the stop at 100 000 words on', async () => {
    const { outcome, plan } = await service().startCloud();
    expect(outcome).toBe('started');
    expect(plan.plan).toBe('cloud');
    expect(plan.features).toEqual({ sync: true, model: true });
    expect(plan.capAtLimit).toBe(true);
    expect(plan.wordsUsedThisCycle).toBe(0);
    expect(plan.renewsOn).toMatch(/^\d{4}-\d{2}-01$/);
    expect(plan.autoRenews).toBe(true);
    expect(await service().getPlan()).toEqual(plan);
  });

  test('switches change one thing each', async () => {
    await service().startCloud();
    expect((await service().setFeature('sync', false)).features).toEqual({ sync: false, model: true });
    expect((await service().setCapAtLimit(false)).capAtLimit).toBe(false);
  });

  test('cancelling goes back to Free', async () => {
    await service().startCloud();
    expect(await service().cancelCloud()).toEqual(FREE_PLAN);
    expect(await service().getPlan()).toEqual(FREE_PLAN);
  });

  test('Free has nothing to switch', async () => {
    expect(await service().setFeature('model', true)).toEqual(FREE_PLAN);
    expect(await service().setCapAtLimit(false)).toEqual(FREE_PLAN);
  });

  test('a damaged store reads as Free', async () => {
    store.set('skjald.cloud.devPlan', '{"plan":"cloud"}');
    expect(await service().getPlan()).toEqual(FREE_PLAN);
  });
});

describe('which service, and where it is bought', () => {
  const phone: PlanEnvironment = { device: 'iphone', native: true };
  const pad: PlanEnvironment = { device: 'ipad', native: true };

  test('flag off: no service on any device, so nothing can call StoreKit', () => {
    for (const env of [phone, pad, desk]) expect(planServiceFor({ skjaldCloud: false }, env)).toBeNull();
  });

  test('iPhone and iPad in the app buy through the App Store', () => {
    expect(planServiceFor({ skjaldCloud: true }, phone)).toBe(storeKitPlanService);
    expect(planServiceFor({ skjaldCloud: true }, pad)).toBe(storeKitPlanService);
    expect(billingFor(phone)).toBe('app-store');
  });

  test('the Mac and other desktops pay by card on Stripe; only a plain browser gets the dev stand-in', () => {
    expect(billingFor(desk)).toBe('card');
    expect(billingFor({ device: 'other', native: true })).toBe('card');
    expect(planServiceFor({ skjaldCloud: true }, desk)?.billing).toBe('card');
    expect(billingFor(browser)).toBe('local');
    expect(planServiceFor({ skjaldCloud: true }, browser)?.billing).toBe('local');
  });

  test('with the flag off nothing is reachable, card or not', () => {
    expect(planServiceFor({ skjaldCloud: false }, desk)).toBeNull();
  });

  test('the phone shell forced on in a browser never reaches StoreKit', () => {
    expect(billingFor({ device: 'iphone', native: false })).toBe('local');
  });

  test('the dev stand-in has no store: no offer, no restore, no outside changes', async () => {
    const dev = service();
    expect(await dev.getOffer()).toBeNull();
    expect(dev.restorePurchases).toBeUndefined();
    expect(dev.onChange).toBeUndefined();
  });
});
