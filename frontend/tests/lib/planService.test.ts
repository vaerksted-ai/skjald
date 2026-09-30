import { afterEach, beforeEach, describe, expect, test } from 'bun:test';

import { FREE_PLAN, planServiceFor, type PlanService } from '../../src/services/planService';

// The dev service reads `window.localStorage`; bun has neither, so give it a Map.
const store = new Map<string, string>();
const fakeWindow = {
  localStorage: {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, value: string) => void store.set(key, value),
  },
};

function service(): PlanService {
  const found = planServiceFor({ skjaldCloud: true });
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
    const plan = await service().startCloud();
    expect(plan.plan).toBe('cloud');
    expect(plan.features).toEqual({ sync: true, model: true });
    expect(plan.capAtLimit).toBe(true);
    expect(plan.wordsUsedThisCycle).toBe(0);
    expect(plan.renewsOn).toMatch(/^\d{4}-\d{2}-01$/);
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
