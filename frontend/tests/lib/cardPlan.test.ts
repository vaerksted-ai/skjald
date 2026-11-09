import { describe, expect, test } from 'bun:test';

import type { CloudStatus } from '../../src/lib/cloudState';
import { FREE_PLAN } from '../../src/services/planState';
import { planFromStatus } from '../../src/services/cardPlanService';
import { cardDisclosure, cancelAction, purchaseNotice } from '../../src/components/settings/plan';

const prefs = { features: { sync: true, model: false }, capAtLimit: false };

const status = (over: Partial<CloudStatus> = {}): CloudStatus => ({
  signedIn: true,
  account: { email: 'a@example.com' },
  tier: { id: 'personal', name: 'Personal Cloud', wordsPerPeriod: 100000 },
  subscription: { status: 'active', expiresAt: '2026-11-05T12:00:00.000Z', willRenew: true },
  usage: { words: 1200, limitWords: 100000, periodStart: '2026-10-05T12:00:00.000Z', periodEnd: '2026-11-05T12:00:00.000Z' },
  trialWordsLeft: null,
  organization: null,
  appAccountToken: null,
  stale: false,
  error: null,
  serviceUrl: 'https://cloud.example',
  tokenKind: 'session',
  ...over,
});

describe('the plan from the Skjald Cloud account', () => {
  test('a tier with a subscription is Cloud, with the usage, the renewal day and the switches', () => {
    const plan = planFromStatus(status(), prefs);
    expect(plan.plan).toBe('cloud');
    expect(plan.wordsUsedThisCycle).toBe(1200);
    expect(plan.autoRenews).toBe(true);
    expect(plan.renewsOn).toMatch(/^2026-11-0[5-6]$/); // the local day of the instant
    expect(plan.features).toEqual(prefs.features);
    expect(plan.capAtLimit).toBe(false);
  });

  test('a subscription that is cancelled but still running says it will not renew', () => {
    expect(planFromStatus(status({ subscription: { status: 'active', expiresAt: '2026-11-05T12:00:00.000Z', willRenew: false } }), prefs).autoRenews).toBe(false);
  });

  test('no tier, no subscription, nobody signed in, or no answer at all is Free', () => {
    expect(planFromStatus(status({ tier: null }), prefs)).toEqual(FREE_PLAN);
    expect(planFromStatus(status({ subscription: null }), prefs)).toEqual(FREE_PLAN);
    expect(planFromStatus(status({ signedIn: false }), prefs)).toEqual(FREE_PLAN);
    expect(planFromStatus(null, prefs)).toEqual(FREE_PLAN);
  });

  test('usage the service did not report is unknown, not zero', () => {
    expect(planFromStatus(status({ usage: null }), prefs).wordsUsedThisCycle).toBeNull();
  });
});

describe('what the paywall says for a card payment', () => {
  test('opening the browser is not a purchase: it says to finish paying there', () => {
    expect(purchaseNotice('in_browser', 'card')).toMatch(/browser/);
    expect(purchaseNotice('failed', 'card')).toMatch(/payment page/);
    expect(purchaseNotice('failed', 'card')).not.toMatch(/App Store/);
  });

  test('the App Store wording is unchanged', () => {
    expect(purchaseNotice('failed')).toMatch(/App Store/);
    expect(purchaseNotice('pending', 'app-store')).toMatch(/approval/);
  });

  test('the disclosure names the price, the VAT, Stripe and where to cancel, and never mentions Apple', () => {
    const text = cardDisclosure('49 kr').join(' ');
    expect(text).toContain('49 kr a month');
    expect(text).toMatch(/25% Danish VAT/);
    expect(text).toMatch(/Stripe/);
    expect(text).toMatch(/Manage billing/);
    expect(text).not.toMatch(/Apple/);
  });

  test('cancelling goes to Stripe, whether or not the plan renews', () => {
    expect(cancelAction('card', true).label).toBe('Manage billing');
    expect(cancelAction('card', false).label).toBe('Manage billing');
    expect(cancelAction('card', true).note).toMatch(/Stripe/);
  });
});
