import { describe, expect, test } from 'bun:test';

import { FREE_PLAN } from '../../src/services/planService';
import { payloadOf, type StoreEntitlement } from '../../src/services/storeKitService';
import {
  SKJALD_CLOUD_PRODUCT_ID,
  localDay,
  planFromEntitlements,
  startOutcomeFor,
  storeKitPlanService,
  type CloudPrefs,
} from '../../src/services/storeKitPlanService';

const prefs: CloudPrefs = { features: { sync: true, model: false }, capAtLimit: false };
const entitlement = (over: Partial<StoreEntitlement> = {}): StoreEntitlement => ({
  productId: SKJALD_CLOUD_PRODUCT_ID,
  expiresAt: '2026-10-15T12:00:00Z',
  willRenew: true,
  isInTrial: false,
  ...over,
});

describe('the product id', () => {
  test('is the placeholder the owner replaces, in one place', () => {
    expect(SKJALD_CLOUD_PRODUCT_ID).toBe('skjald.cloud.monthly');
  });
});

describe('planFromEntitlements', () => {
  test('no entitlements is Free', () => {
    expect(planFromEntitlements([], SKJALD_CLOUD_PRODUCT_ID, prefs)).toEqual(FREE_PLAN);
  });

  test('an entitlement for another product is Free', () => {
    expect(planFromEntitlements([entitlement({ productId: 'something.else' })], SKJALD_CLOUD_PRODUCT_ID, prefs)).toEqual(
      FREE_PLAN,
    );
  });

  test('an active entitlement is Cloud, with usage unknown rather than 0', () => {
    const plan = planFromEntitlements([entitlement()], SKJALD_CLOUD_PRODUCT_ID, prefs);
    expect(plan.plan).toBe('cloud');
    expect(plan.wordsUsedThisCycle).toBeNull();
    expect(plan.autoRenews).toBe(true);
    expect(plan.renewsOn).toBe('2026-10-15');
  });

  test('the switches are the local preferences', () => {
    const plan = planFromEntitlements([entitlement()], SKJALD_CLOUD_PRODUCT_ID, prefs);
    expect(plan.features).toEqual({ sync: true, model: false });
    expect(plan.capAtLimit).toBe(false);
  });

  test('a cancelled subscription is still Cloud until it ends, and does not renew', () => {
    const plan = planFromEntitlements([entitlement({ willRenew: false })], SKJALD_CLOUD_PRODUCT_ID, prefs);
    expect(plan.plan).toBe('cloud');
    expect(plan.autoRenews).toBe(false);
  });

  test('an entitlement with no end has no renewal day', () => {
    expect(planFromEntitlements([entitlement({ expiresAt: undefined })], SKJALD_CLOUD_PRODUCT_ID, prefs).renewsOn).toBeNull();
  });
});

describe('localDay', () => {
  test('is a YYYY-MM-DD day', () => {
    expect(localDay('2026-10-15T12:00:00Z')).toBe('2026-10-15');
  });

  test('is null for nothing or nonsense', () => {
    expect(localDay(undefined)).toBeNull();
    expect(localDay('')).toBeNull();
    expect(localDay('soon')).toBeNull();
  });
});

describe('startOutcomeFor', () => {
  test('maps every purchase state; unverified never starts anything', () => {
    expect(startOutcomeFor('success')).toBe('started');
    expect(startOutcomeFor('pending')).toBe('pending');
    expect(startOutcomeFor('cancelled')).toBe('cancelled');
    expect(startOutcomeFor('unverified')).toBe('unverified');
  });
});

describe('payloadOf', () => {
  test('an unsupported answer (off iOS) is null', () => {
    expect(payloadOf({ supported: false })).toBeNull();
  });

  test('a supported answer is its payload', () => {
    expect(payloadOf({ supported: true, active: [] })?.active).toEqual([]);
  });
});

describe('the App Store service', () => {
  test('says it bills through the App Store, and can restore and listen', () => {
    expect(storeKitPlanService.billing).toBe('app-store');
    expect(storeKitPlanService.restorePurchases).toBeDefined();
    expect(storeKitPlanService.onChange).toBeDefined();
  });
});
