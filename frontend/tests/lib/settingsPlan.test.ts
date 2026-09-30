import { describe, expect, test } from 'bun:test';

import { settingsGroups, meterIsNearLimit } from '../../src/components/settings/model';
import {
  CLOUD_WORDS_INCLUDED,
  PAYWALL_CLOUD_ROWS,
  PAYWALL_FREE_ROWS,
  capCopy,
  cloudOfferLine,
  costOfExtraWords,
  formatCycleDay,
  formatKr,
  formatWords,
  formatWordsShort,
  hoursEstimate,
  nextCycleStart,
  paywallEyebrow,
  paywallFootnote,
  planCards,
  planDescription,
  renewalLine,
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
  ...over,
});

describe('flag off is inert', () => {
  const off = { skjaldCloud: false };
  const on = { skjaldCloud: true };

  test('the Plan page shows the Free card and no Cloud card, whatever the plan is', () => {
    expect(planCards(off, null)).toEqual(['your-plan']);
    expect(planCards(off, 'free')).toEqual(['your-plan']);
    expect(planCards(off, 'cloud')).toEqual(['your-plan']);
  });

  test('there is no plan service to reach', () => {
    expect(planServiceFor(off)).toBeNull();
    expect(planServiceFor(on)).not.toBeNull();
  });

  test('the Plan row in the list stays on Free', () => {
    expect(planDescription(null, 'iPad')).toBe('Free · on this iPad');
    expect(settingsGroups('mac')[0].description).toBe('Free · on this Mac');
  });
});

describe('planCards with Skjald Cloud on', () => {
  const on = { skjaldCloud: true };

  test('Free adds the optional Cloud card', () => {
    expect(planCards(on, 'free')).toEqual(['your-plan', 'cloud-offer']);
  });

  test('Cloud shows the plan, the meter, the switches and the limit', () => {
    expect(planCards(on, 'cloud')).toEqual(['your-plan', 'this-month', 'use-the-cloud', 'at-the-limit']);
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
    expect(renewalLine('2026-08-01')).toBe('39 kr a month · renews 1 August');
    expect(cloudOfferLine()).toEqual({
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
