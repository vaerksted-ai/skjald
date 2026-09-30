import { describe, expect, test } from 'bun:test';

import { settingsGroups, meterIsNearLimit } from '../../src/components/settings/model';
import {
  CLOUD_WORDS_INCLUDED,
  PAYWALL_CLOUD_ROWS,
  PAYWALL_FREE_ROWS,
  capCopy,
  cancelAction,
  cloudOfferLine,
  costOfExtraWords,
  formatCycleDay,
  formatKr,
  formatWords,
  formatWordsShort,
  hoursEstimate,
  nextCycleStart,
  CLOUD_NOT_AVAILABLE_NOTE,
  PAYWALL_LEGAL_LINKS,
  paywallEyebrow,
  paywallFootnote,
  planCards,
  planDescription,
  priceLabel,
  pricePerMonth,
  purchaseNotice,
  renewalLine,
  restoreNotice,
  subscriptionDisclosure,
  wordsMeterCopy,
} from '../../src/components/settings/plan';
import { FREE_PLAN, planServiceFor, type PlanState } from '../../src/services/planService';

const NNBSP = ' ';
const cloud = (over: Partial<PlanState> = {}): PlanState => ({
  plan: 'cloud',
  features: { sync: true, model: true },
  capAtLimit: true,
  wordsUsedThisCycle: 14_200,
  renewsOn: '2026-10-01',
  autoRenews: true,
  ...over,
});

describe('flag off is inert', () => {
  const off = { skjaldCloud: false };
  const on = { skjaldCloud: true };

  test('the Plan page shows the Free card and no Cloud card, whatever the plan is', () => {
    expect(planCards(off, null)).toEqual(['your-plan']);
    expect(planCards(off, FREE_PLAN)).toEqual(['your-plan']);
    expect(planCards(off, cloud())).toEqual(['your-plan']);
  });

  test('there is no plan service to reach', () => {
    expect(planServiceFor(off, { device: 'ipad', native: true })).toBeNull();
    expect(planServiceFor(on, { device: 'ipad', native: true })).not.toBeNull();
  });

  test('the Plan row in the list stays on Free', () => {
    expect(planDescription(null, 'iPad')).toBe('Free · on this iPad');
    expect(settingsGroups('mac')[0].description).toBe('Free · on this Mac');
  });
});

describe('planCards with Skjald Cloud on', () => {
  const on = { skjaldCloud: true };

  test('Free adds the optional Cloud card', () => {
    expect(planCards(on, FREE_PLAN)).toEqual(['your-plan', 'cloud-offer']);
  });

  test('Cloud shows the plan, the meter, the switches and the limit', () => {
    expect(planCards(on, cloud())).toEqual(['your-plan', 'this-month', 'use-the-cloud', 'at-the-limit']);
  });

  test('unknown usage drops the meter and the limit card, not a 0 meter', () => {
    expect(planCards(on, cloud({ wordsUsedThisCycle: null }))).toEqual(['your-plan', 'use-the-cloud']);
    expect(planCards(on, cloud({ wordsUsedThisCycle: 0 }))).toContain('this-month');
  });

  test('nothing is guessed before the service answers', () => {
    expect(planCards(on, null)).toEqual([]);
  });
});

describe('planDescription and the settings list', () => {
  test('Free and no plan read the same', () => {
    expect(planDescription(FREE_PLAN, 'iPhone')).toBe('Free · on this iPhone');
    expect(planDescription(null, 'iPhone')).toBe('Free · on this iPhone');
  });

  test('Cloud shows the words used, as in the prototype', () => {
    expect(planDescription(cloud(), 'iPad')).toBe('Skjald Cloud · 14k of 100k words');
    expect(settingsGroups('ipad', cloud())[0].description).toBe('Skjald Cloud · 14k of 100k words');
  });

  test('Cloud with unknown usage names no count', () => {
    expect(planDescription(cloud({ wordsUsedThisCycle: null }), 'iPhone')).toBe('Skjald Cloud');
    expect(planDescription(cloud({ wordsUsedThisCycle: 0 }), 'iPhone')).toBe('Skjald Cloud · 0k of 100k words');
  });

  test('only the Plan row depends on the plan', () => {
    expect(settingsGroups('ipad', cloud()).slice(1)).toEqual(settingsGroups('ipad').slice(1));
  });
});

describe('formatting', () => {
  test('words are grouped with a narrow no-break space', () => {
    expect(formatWords(100_000)).toBe(`100${NNBSP}000`);
    expect(formatWords(14_200)).toBe(`14${NNBSP}200`);
    expect(formatWords(999)).toBe('999');
    expect(formatWords(1000)).toBe(`1${NNBSP}000`);
    expect(formatWords(0)).toBe('0');
  });

  test('short words round to thousands', () => {
    expect(formatWordsShort(14_200)).toBe('14k');
    expect(formatWordsShort(100_000)).toBe('100k');
    expect(formatWordsShort(41_600)).toBe('42k');
  });

  test('kr uses the Danish decimal comma', () => {
    expect(formatKr(0.5)).toBe('0,50 kr');
    expect(formatKr(39)).toBe('39 kr');
    expect(formatKr(0)).toBe('0 kr');
    expect(formatKr(1.2)).toBe('1,20 kr');
  });

  test('a cycle day reads "1 August"', () => {
    expect(formatCycleDay('2026-08-01')).toBe('1 August');
    expect(formatCycleDay('2026-10-01')).toBe('1 October');
    expect(formatCycleDay('nonsense')).toBe('');
    expect(formatCycleDay('2026-13-01')).toBe('');
  });

  test('the cycle starts on the first of next month', () => {
    expect(nextCycleStart(new Date(2026, 8, 30))).toBe('2026-10-01');
    expect(nextCycleStart(new Date(2026, 11, 15))).toBe('2027-01-01');
  });
});

describe('costOfExtraWords', () => {
  test('is 0,50 kr per 1 000 words past 100 000 when the cap is off', () => {
    expect(costOfExtraWords(101_000, false)).toBe(0.5);
    expect(costOfExtraWords(110_000, false)).toBe(5);
    expect(costOfExtraWords(100_400, false)).toBe(0.2);
  });

  test('is nothing while the cap is on', () => {
    expect(costOfExtraWords(150_000, true)).toBe(0);
  });

  test('is nothing under the limit', () => {
    expect(costOfExtraWords(100_000, false)).toBe(0);
    expect(costOfExtraWords(0, false)).toBe(0);
  });
});

describe('hoursEstimate', () => {
  test('100 000 words is about 11 hours', () => {
    expect(hoursEstimate(CLOUD_WORDS_INCLUDED)).toBe(11);
    expect(hoursEstimate(0)).toBe(0);
    expect(hoursEstimate(50_000)).toBe(6);
  });
});

describe('the Words used row', () => {
  test('shows the count of the limit and the reset day', () => {
    const meter = wordsMeterCopy(14_200, true, '2026-08-01', 'iPad');
    expect(meter.value).toBe(`14${NNBSP}200 of 100${NNBSP}000`);
    expect(meter.fraction).toBeCloseTo(0.142);
    expect(meter.description).toBe('Resets on 1 August. Only cloud work counts; nothing done on this iPad does.');
    expect(meter.nearLimitDescription).toBe('Close to the limit. You will get a notice before anything changes.');
  });

  test('the note changes at 80%', () => {
    expect(meterIsNearLimit(wordsMeterCopy(79_999, true, null, 'Mac').fraction)).toBe(false);
    expect(meterIsNearLimit(wordsMeterCopy(80_000, true, null, 'Mac').fraction)).toBe(true);
  });

  test('past the limit with the cap off, it says what the extra words cost', () => {
    const meter = wordsMeterCopy(110_000, false, null, 'Mac');
    expect(meter.nearLimitDescription).toBe(`10${NNBSP}000 words past the included 100${NNBSP}000 so far cost 5 kr.`);
  });
});

describe('the limit row', () => {
  test('on: Cloud pauses and the device keeps working', () => {
    expect(capCopy(true, '2026-08-01', 'iPad')).toEqual({
      title: `Stop at 100${NNBSP}000 words`,
      description: 'Cloud pauses until 1 August. Everything on this iPad keeps working.',
    });
  });

  test('off: extra words cost 0,50 kr per 1 000', () => {
    expect(capCopy(false, '2026-08-01', 'iPad').description).toBe(
      `Extra words cost 0,50 kr per 1${NNBSP}000. You get a notice at 80%.`,
    );
  });
});

describe('plan copy', () => {
  test('renewal and offer lines', () => {
    expect(renewalLine('2026-08-01', true, '39 kr')).toBe('39 kr a month · renews 1 August');
    expect(cloudOfferLine('39 kr')).toEqual({
      title: '39 kr a month',
      description: `100${NNBSP}000 words included, about 11 hours of meetings. Cancel any time.`,
    });
  });

  test('the paywall lists Free and Cloud as designed', () => {
    expect(PAYWALL_FREE_ROWS).toEqual(['Unlimited recording and transcription', 'Outcomes, Ask and export', 'No account']);
    expect(PAYWALL_CLOUD_ROWS).toEqual([
      'Everything in Free',
      'Sync between iPhone, iPad and Mac',
      'A larger model for hard audio',
      `100${NNBSP}000 words a month, about 11 hours`,
    ]);
  });

  test('the paywall footnote names the device', () => {
    expect(paywallFootnote('iPad')).toBe(
      'Cancel any time and you are back on Free with nothing lost. Audio never leaves this iPad.',
    );
    expect(paywallFootnote('computer')).toContain('never leaves this computer.');
  });

  test('the eyebrow says where the paywall was opened from', () => {
    expect(paywallEyebrow('plan')).toBe('Optional plan');
    expect(paywallEyebrow('sync')).toBe('Sync is part of Cloud');
    expect(paywallEyebrow('model')).toBe('The larger model is part of Cloud');
  });
});

describe("the price is the store's on the App Store and the prototype's elsewhere", () => {
  test("through the App Store it is the store's string, or unknown", () => {
    expect(priceLabel('app-store', { displayPrice: '$4.99' })).toBe('$4.99');
    expect(priceLabel('app-store', null)).toBeNull();
  });

  test('the stand-in quotes 39 kr whatever an offer says', () => {
    expect(priceLabel('local', null)).toBe('39 kr');
    expect(priceLabel('local', { displayPrice: '$4.99' })).toBe('39 kr');
  });

  test("the store's price reaches every line that quotes one", () => {
    const price = '39,00 kr.';
    expect(pricePerMonth(price)).toBe('39,00 kr. a month');
    expect(cloudOfferLine(price).title).toBe('39,00 kr. a month');
    expect(renewalLine('2026-08-01', true, price)).toBe('39,00 kr. a month · renews 1 August');
    expect(subscriptionDisclosure(price)[0]).toContain('39,00 kr. a month');
  });

  test('no price is never replaced by a made-up one', () => {
    expect(pricePerMonth(null)).toBe('Price not available');
    expect(cloudOfferLine(null).title).toBe('Price not available');
    expect(renewalLine('2026-08-01', true, null)).not.toContain('kr');
    expect(subscriptionDisclosure(null)[0]).not.toMatch(/\d/);
  });
});

describe('a cancelled plan', () => {
  test('says when it ends, and no price', () => {
    expect(renewalLine('2026-08-01', false, '39 kr')).toBe('Cancelled · ends 1 August');
    expect(renewalLine(null, false, '39 kr')).toBe('Cancelled · does not renew');
  });
});

describe("Apple's subscription disclosure", () => {
  const text = subscriptionDisclosure('39 kr').join(' ');

  test('says what it is, when the Apple ID is charged, how it renews and where to cancel', () => {
    expect(text).toContain('auto-renewing monthly subscription');
    expect(text).toContain('charged to your Apple ID account when you confirm the purchase');
    expect(text).toContain('renews automatically unless it is cancelled at least 24 hours before the end of the current period');
    expect(text).toContain('Settings > Apple ID > Subscriptions');
  });

  test('the paywall links the Terms of Use and the Privacy Policy, still placeholders', () => {
    expect(PAYWALL_LEGAL_LINKS.map((l) => l.label)).toEqual(['Terms of Use', 'Privacy Policy']);
    for (const { url } of PAYWALL_LEGAL_LINKS) expect(url).toContain('.invalid/TODO');
  });
});

describe('purchase and restore notices', () => {
  test('backing out and starting say nothing', () => {
    expect(purchaseNotice('cancelled')).toBeNull();
    expect(purchaseNotice('started')).toBeNull();
  });

  test('Ask to Buy waits for approval', () => {
    expect(purchaseNotice('pending')).toContain('Waiting for approval');
  });

  test('an unverified purchase and a failure each say so plainly', () => {
    expect(purchaseNotice('unverified')).toContain('could not confirm');
    expect(purchaseNotice('failed')).toContain('Something went wrong');
  });

  test('restore says what it found', () => {
    expect(restoreNotice('cloud', 'iPad')).toBe('Skjald Cloud is active on this iPad.');
    expect(restoreNotice('free', 'iPad')).toBe('No Skjald Cloud subscription was found for this Apple ID.');
    expect(restoreNotice('failed', 'iPad')).toContain('Could not reach the App Store');
  });
});

describe('cancelling', () => {
  test('the stand-in cancels in the app', () => {
    expect(cancelAction('local', true)).toEqual({ label: 'Cancel plan', note: null });
  });

  test("through the App Store it opens Apple's management and says so", () => {
    const action = cancelAction('app-store', true);
    expect(action.label).toBe('Cancel plan');
    expect(action.note).toContain('managed with Apple');
    expect(cancelAction('app-store', false).label).toBe('Manage');
  });
});

test('the honest line about what does not exist yet', () => {
  expect(CLOUD_NOT_AVAILABLE_NOTE).toBe('Sync and the larger model are not available yet.');
});
