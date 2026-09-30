import type { CloudFeature, PlanKind, PlanState } from '@/services/planService';
import type { SettingsFlags } from './model';

/**
 * Settings > Plan on Skjald Cloud: the numbers, the wording and the small
 * calculations, pure so they can be tested without a DOM. The copy is the
 * prototype's (`plan`, `paywall`, `CLOUD`); nothing here talks to a service.
 */

/** 39 kr a month (prototype `CLOUD.price`). */
export const CLOUD_PRICE_KR = 39;
/** Words included each cycle (prototype `CLOUD.words`). */
export const CLOUD_WORDS_INCLUDED = 100_000;
/** Extra words cost this much per 1 000 when "Stop at 100 000 words" is off (prototype `CLOUD.over`, 0,50 kr). */
export const EXTRA_KR_PER_1000_WORDS = 0.5;

/** "About 11 hours" of meetings per 100 000 words (prototype `CLOUD.hours`). */
const HOURS_PER_INCLUDED_WORDS = 11;

/** What the paywall says a feature is called: it picks the eyebrow (prototype `paywallFrom`). */
export type PaywallSource = 'plan' | CloudFeature;

/** Shown wherever the local stand-in service is in use, so nobody mistakes it for billing. */
export const PLAN_PREVIEW_LABEL = 'Preview · not connected to a service';

/** A narrow no-break space: "100 000" never wraps in the middle of the number. */
const GROUP_SEPARATOR = ' ';

/** "42 000", "100 000": thousands grouped with a narrow no-break space (the prototype's `num`). */
export function formatWords(words: number): string {
  return String(Math.max(0, Math.round(words))).replace(/\B(?=(\d{3})+(?!\d))/g, GROUP_SEPARATOR);
}

/** "14k", "100k": the Plan row's live description. */
export function formatWordsShort(words: number): string {
  return `${Math.round(words / 1000)}k`;
}

/** "39 kr", "0,50 kr": whole amounts bare, the rest with two decimals and the Danish comma. */
export function formatKr(amount: number): string {
  const rounded = Math.round(amount * 100) / 100;
  const text = Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(2).replace('.', ',');
  return `${text} kr`;
}

/**
 * What the words past the included amount cost this cycle, in kr. Zero while
 * "Stop at 100 000 words" is on (Cloud pauses instead) or under the limit.
 * Billed pro rata: 0,50 kr per 1 000 words, to the nearest øre.
 */
export function costOfExtraWords(wordsUsed: number, capAtLimit: boolean): number {
  if (capAtLimit) return 0;
  const extra = Math.max(0, wordsUsed - CLOUD_WORDS_INCLUDED);
  return Math.round((extra / 1000) * EXTRA_KR_PER_1000_WORDS * 100) / 100;
}

/** About how many hours of meetings a number of words is (11 hours per 100 000). */
export function hoursEstimate(words: number): number {
  return Math.round((words * HOURS_PER_INCLUDED_WORDS) / CLOUD_WORDS_INCLUDED);
}

const MONTHS = [
  'January',
  'February',
  'March',
  'April',
  'May',
  'June',
  'July',
  'August',
  'September',
  'October',
  'November',
  'December',
] as const;

/** "1 August" for a `YYYY-MM-DD` day; empty for anything else. */
export function formatCycleDay(iso: string): string {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  if (!match) return '';
  const month = MONTHS[Number(match[2]) - 1];
  return month ? `${Number(match[3])} ${month}` : '';
}

/** The first of next month, as `YYYY-MM-DD`: when a cycle resets and the plan renews. */
export function nextCycleStart(from: Date): string {
  const next = new Date(from.getFullYear(), from.getMonth() + 1, 1);
  const month = String(next.getMonth() + 1).padStart(2, '0');
  return `${next.getFullYear()}-${month}-01`;
}

/**
 * The Plan row's live description in the settings list. Prototype: "Free · on
 * this iPad", and on Cloud "Skjald Cloud · 14k of 100k words".
 */
export function planDescription(plan: PlanState | null, deviceName: string): string {
  if (plan?.plan !== 'cloud') return `Free · on this ${deviceName}`;
  return `Skjald Cloud · ${formatWordsShort(plan.wordsUsedThisCycle)} of ${formatWordsShort(CLOUD_WORDS_INCLUDED)} words`;
}

export type PlanCardId = 'your-plan' | 'cloud-offer' | 'this-month' | 'use-the-cloud' | 'at-the-limit';

/**
 * The cards Settings > Plan shows. With Skjald Cloud off that is the Free card
 * and nothing else, whatever `plan` says: no Cloud copy exists on the page.
 * `plan` is null until the service has answered, and nothing is guessed then.
 */
export function planCards(flags: Pick<SettingsFlags, 'skjaldCloud'>, plan: PlanKind | null): PlanCardId[] {
  if (!flags.skjaldCloud) return ['your-plan'];
  if (plan === null) return [];
  return plan === 'cloud'
    ? ['your-plan', 'this-month', 'use-the-cloud', 'at-the-limit']
    : ['your-plan', 'cloud-offer'];
}

export interface WordsMeterCopy {
  /** "14 200 of 100 000". */
  value: string;
  /** 0 to 1 and beyond; the meter clamps it. */
  fraction: number;
  description: string;
  /** Replaces `description` from 80% (`meterIsNearLimit`). */
  nearLimitDescription: string;
}

/** The "Words used" row. `resetsOn` is a `YYYY-MM-DD` day. */
export function wordsMeterCopy(
  wordsUsed: number,
  capAtLimit: boolean,
  resetsOn: string | null,
  deviceName: string,
): WordsMeterCopy {
  const day = resetsOn ? formatCycleDay(resetsOn) : '';
  const extraCost = costOfExtraWords(wordsUsed, capAtLimit);
  return {
    value: `${formatWords(wordsUsed)} of ${formatWords(CLOUD_WORDS_INCLUDED)}`,
    fraction: wordsUsed / CLOUD_WORDS_INCLUDED,
    description: `${day ? `Resets on ${day}. ` : ''}Only cloud work counts; nothing done on this ${deviceName} does.`,
    nearLimitDescription:
      extraCost > 0
        ? `${formatWords(wordsUsed - CLOUD_WORDS_INCLUDED)} words past the included ${formatWords(CLOUD_WORDS_INCLUDED)} so far cost ${formatKr(extraCost)}.`
        : 'Close to the limit. You will get a notice before anything changes.',
  };
}

/** The "Stop at 100 000 words" row: its title and its note for each state. */
export function capCopy(
  capAtLimit: boolean,
  resetsOn: string | null,
  deviceName: string,
): { title: string; description: string } {
  const day = resetsOn ? formatCycleDay(resetsOn) : '';
  return {
    title: `Stop at ${formatWords(CLOUD_WORDS_INCLUDED)} words`,
    description: capAtLimit
      ? `Cloud pauses${day ? ` until ${day}` : ''}. Everything on this ${deviceName} keeps working.`
      : `Extra words cost ${formatKr(EXTRA_KR_PER_1000_WORDS)} per ${formatWords(1000)}. You get a notice at 80%.`,
  };
}

/** The line under "Your plan" once on Cloud: "39 kr a month · renews 1 August". */
export function renewalLine(renewsOn: string | null): string {
  const day = renewsOn ? formatCycleDay(renewsOn) : '';
  return `${formatKr(CLOUD_PRICE_KR)} a month${day ? ` · renews ${day}` : ''}`;
}

/** The offer row on the Free page: its title and note. */
export function cloudOfferLine(): { title: string; description: string } {
  return {
    title: `${formatKr(CLOUD_PRICE_KR)} a month`,
    description: `${formatWords(CLOUD_WORDS_INCLUDED)} words included, about ${hoursEstimate(CLOUD_WORDS_INCLUDED)} hours of meetings. Cancel any time.`,
  };
}

/** The paywall's small heading (prototype `paywallEyebrow`). */
export function paywallEyebrow(source: PaywallSource): string {
  switch (source) {
    case 'model':
      return 'The larger model is part of Cloud';
    case 'sync':
      return 'Sync is part of Cloud';
    case 'plan':
      return 'Optional plan';
  }
}

export const PAYWALL_FREE_ROWS: readonly string[] = [
  'Unlimited recording and transcription',
  'Outcomes, Ask and export',
  'No account',
];

export const PAYWALL_CLOUD_ROWS: readonly string[] = [
  'Everything in Free',
  'Sync between iPhone, iPad and Mac',
  'A larger model for hard audio',
  `${formatWords(CLOUD_WORDS_INCLUDED)} words a month, about ${hoursEstimate(CLOUD_WORDS_INCLUDED)} hours`,
];

/** The paywall's footnote, with the device's name ("iPad", "iPhone", "Mac", "computer"). */
export function paywallFootnote(deviceName: string): string {
  return `Cancel any time and you are back on Free with nothing lost. Audio never leaves this ${deviceName}.`;
}
