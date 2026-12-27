import { describe, expect, test } from 'bun:test';
import {
  CLOUD_PRODUCT_IDS,
  CLOUD_PRODUCTS,
  formatCardPrice,
  offersFromStore,
  offersWithCardPrices,
  offersWithoutPrices,
  productForTier,
  upgradeOffers,
} from '../../src/lib/cloudTiers';
import { planFromEntitlements } from '../../src/services/storeKitPlanService';

const store = (...ids: string[]) => ids.map((id) => ({ id, displayPrice: `${id} kr.` }));

describe('cloud tiers', () => {
  test('product ids are strings, one per tier, in rank order', () => {
    expect(CLOUD_PRODUCT_IDS).toEqual(['3005', '3006']);
    expect(CLOUD_PRODUCTS.map((p) => p.rank)).toEqual([3, 6]);
    // The retired Personal Cloud (3002) and Business (3003) are not for sale.
    expect(CLOUD_PRODUCT_IDS).not.toContain('3002');
    expect(CLOUD_PRODUCT_IDS).not.toContain('3003');
    expect(productForTier(undefined)?.tier).toBe('cloud39');
    expect(productForTier('cloud79')?.productId).toBe('3006');
    expect(productForTier('pro')).toBeUndefined();
  });

  test('only the plans the store has are offered, with the store price', () => {
    expect(offersFromStore(store('3005', '3006')).map((o) => [o.tier, o.displayPrice])).toEqual([
      ['cloud39', '3005 kr.'],
      ['cloud79', '3006 kr.'],
    ]);
    expect(offersFromStore(store('3005')).map((o) => o.tier)).toEqual(['cloud39']);
    expect(offersFromStore(store('3002', '3003'))).toEqual([]);
    expect(offersFromStore(store('9999'))).toEqual([]);
    expect(offersFromStore([])).toEqual([]);
  });

  test('without a store every plan is listed with no price', () => {
    expect(offersWithoutPrices().map((o) => [o.tier, o.displayPrice])).toEqual([
      ['cloud39', null],
      ['cloud79', null],
    ]);
  });

  test('an upgrade is only ever a bigger plan', () => {
    const offers = offersWithoutPrices();
    expect(upgradeOffers(offers, null).map((o) => o.tier)).toEqual(['cloud39', 'cloud79']);
    expect(upgradeOffers(offers, 'cloud39').map((o) => o.tier)).toEqual(['cloud79']);
    expect(upgradeOffers(offers, 'cloud79')).toEqual([]);
    expect(upgradeOffers(offers, 'enterprise').map((o) => o.tier)).toEqual(['cloud39', 'cloud79']);
  });

  test('a Cloud 79 subscriber is on Cloud, not Free', () => {
    const prefs = { features: { sync: true, model: true }, capAtLimit: true };
    const business = [{ productId: '3006', expiresAt: '2026-12-01T00:00:00Z', willRenew: true }];
    expect(planFromEntitlements(business as never, CLOUD_PRODUCT_IDS, prefs).plan).toBe('cloud');
    expect(planFromEntitlements([{ productId: 'other', willRenew: true }] as never, CLOUD_PRODUCT_IDS, prefs).plan).toBe('free');
  });
});

describe('card prices', () => {
  test('formats Stripe minor units in the currency', () => {
    expect(formatCardPrice({ tier: 'cloud39', amount: 3900, currency: 'dkk', interval: 'month' }, 'da-DK')).toMatch(/^39\s?kr/);
    expect(formatCardPrice({ tier: 'personal', amount: 900, currency: 'usd', interval: 'month' }, 'en-US')).toBe('$9');
    expect(formatCardPrice({ tier: 'personal', amount: 949, currency: 'usd', interval: 'month' }, 'en-US')).toBe('$9.49');
    expect(formatCardPrice({ tier: 'personal', amount: 1000, currency: 'jpy', interval: 'month' }, 'en-US')).toMatch(/1,000/);
  });

  test('prices the plans the service knows and leaves the rest without one', () => {
    const offers = offersWithCardPrices([{ tier: 'cloud79', amount: 7900, currency: 'dkk', interval: 'month' }], 'da-DK');
    expect(offers.map((o) => [o.tier, o.displayPrice === null])).toEqual([['cloud39', true], ['cloud79', false]]);
  });
});
