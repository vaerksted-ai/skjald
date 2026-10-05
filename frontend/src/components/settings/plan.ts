import { entitlementErrorCopy } from '@/lib/cloudState';
import type { BillingKind, CloudFeature, CloudOffer, PlanKind, PlanState, StartOutcome } from '@/services/planService';
import type { SettingsFlags } from './model';

/**
 * Settings > Skjald Cloud: the numbers, the wording and the small
 * calculations, pure so they can be tested without a DOM. The copy is the
 * prototype's (`plan`, `paywall`, `CLOUD`); nothing here talks to a service.
 */

/** 39 kr a month (prototype `CLOUD.price`). */
export const CLOUD_PRICE_KR = 39;
/** Words included each cycle (prototype `CLOUD.words`). */
export const CLOUD_WORDS_INCLUDED = 100_000;
/** Extra words cost this much per 1 000 when "Stop at 100 000 words" is off (prototype `CLOUD.over`, 0,50 kr). */
export const EXTRA_KR_PER_1000_WORDS = 0.5;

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

export type PlanCardId = 'your-plan' | 'cloud-offer' | 'this-month' | 'use-the-cloud' | 'at-the-limit';

/**
 * The cards Settings > Plan shows. With Skjald Cloud off that is the Free card
 * and nothing else, whatever `plan` says: no Cloud copy exists on the page.
 * `plan` is null until the service has answered, and nothing is guessed then.
 * When nothing measures usage (`wordsUsedThisCycle` is null) there is no
 * "This month" meter and no "At the limit" card: both talk about a count that
 * does not exist.
 */
export function planCards(flags: Pick<SettingsFlags, 'skjaldCloud'>, plan: PlanState | null): PlanCardId[] {
  if (!flags.skjaldCloud) return ['your-plan'];
  if (plan === null) return [];
  if (plan.plan !== 'cloud') return ['cloud-offer', 'your-plan'];
  return plan.wordsUsedThisCycle === null
    ? ['your-plan', 'use-the-cloud']
    : ['your-plan', 'this-month', 'use-the-cloud', 'at-the-limit'];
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

/**
 * The price to quote, or null when it is not known. Through the App Store it is
 * the store's own localized string and nothing else (Apple's rule), so null
 * until the store has answered; the stand-in quotes the prototype's 39 kr.
 */
export function priceLabel(billing: BillingKind, offer: CloudOffer | null): string | null {
  return billing === 'app-store' ? (offer?.displayPrice ?? null) : formatKr(CLOUD_PRICE_KR);
}

/** "39 kr a month", or what stands in for it while the store's price is unknown. */
export function pricePerMonth(price: string | null): string {
  return price ? `${price} a month` : 'Price not available';
}

/**
 * The line under "Your plan" once on Cloud: "39 kr a month · renews 1 August",
 * or, once cancelled, "Ends 1 August" (the plan runs to the end of the paid month).
 */
export function renewalLine(renewsOn: string | null, autoRenews: boolean, price: string | null): string {
  const day = renewsOn ? formatCycleDay(renewsOn) : '';
  if (!autoRenews) return day ? `Cancelled · ends ${day}` : 'Cancelled · does not renew';
  return `${pricePerMonth(price)}${day ? ` · renews ${day}` : ''}`;
}

/** The five points of the offer on the Skjald Cloud page (prototype `cloudPoints`). */
export const CLOUD_POINTS: readonly string[] = [
  'Process on our cloud instead of the device',
  'Sync outcomes and transcripts between iPhone, iPad and Mac',
  'A larger model for hard audio',
  `${formatWords(CLOUD_WORDS_INCLUDED)} words a month`,
  'Cancel any time, nothing lost',
];

/** The four points on the purchase card (prototype `planPoints`). */
export const PLAN_CARD_POINTS: readonly string[] = [
  `${formatWords(CLOUD_WORDS_INCLUDED)} cloud words a month`,
  'A larger model for hard audio',
  'Sync between iPhone, iPad, Mac and Watch',
  'Cloud processing instead of the device',
];

/** Purchase card copy (prototype plan sheet). */
export const PLAN_CARD_EYEBROW = 'Skjald Cloud';
export const PLAN_BILLING_NOTE =
  'Billed by Apple to your Apple Account. Renews every month until you cancel, which you can do any time in iOS Settings. Free keeps everything on the device.';
export const PLAN_CONFIRMING = 'Confirming with the App Store…';
export const PLAN_ACTIVE_NOTE =
  'Cloud processing, the larger model and sync are now available in Settings. Past 100 000 words, processing goes back to the device. Nothing is billed extra.';
export const PLAN_TEAM_LABEL = 'Team and Enterprise';
/** PLACEHOLDER on a reserved domain, like the legal URLs below: the owner supplies the real page. */
export const PLAN_TEAM_URL = 'https://example.invalid/TODO-skjald-team-and-enterprise';

/** The price shown on the card: the store's own string, else the prototype's "39 kr". */
export function cardPrice(price: string | null): string {
  return price ?? formatKr(CLOUD_PRICE_KR);
}

/** "Subscribe · 39 kr a month". */
export function subscribeLabel(price: string | null): string {
  return `Subscribe · ${cardPrice(price)} a month`;
}

/** The active card's headline: "Renews 1 August for 39 kr." */
export function activeHeadline(renewsOn: string | null, autoRenews: boolean, price: string | null): string {
  const day = renewsOn ? formatCycleDay(renewsOn) : '';
  if (!autoRenews) return day ? `Ends ${day}.` : 'Does not renew.';
  return `${day ? `Renews ${day}` : 'Renews monthly'} for ${cardPrice(price)}.`;
}

/** Cloud page cloud rows (prototype `Skjald Cloud` section). */
export const CLOUD_PAGE_COPY = {
  planTitle: 'Skjald Cloud',
  planOff: 'Not started.',
  modelTitle: 'Larger model for hard audio',
  modelNote: 'Used when the recording is noisy.',
  syncTitle: 'Sync outcomes and transcripts',
  syncNote: 'iPhone, iPad, Mac and Watch.',
  wordsTitle: 'Words processed this month',
  cloudNote:
    'With cloud processing on, audio is uploaded, transcribed and deleted when transcription ends; the text is kept for at most 24 hours so your device can fetch it. Cancel any time and you are back on Free with nothing lost.',
} as const;

/** Where "Process on" stands once the plan is Free: Cloud cannot stay chosen without the plan. */
export function shouldResetProcessOn(plan: PlanState | null, chosen: 'device' | 'cloud' | null): boolean {
  return plan !== null && plan.plan !== 'cloud' && chosen === 'cloud';
}

/** What stays free, said under the points; names the device ("phone", "iPad", "Mac"). */
export function cloudFreeNote(deviceWord: string): string {
  return `Free stays free: unlimited recording, transcription and outcomes on this ${deviceWord}. Cloud syncs text between your devices. Audio stays here unless you choose Cloud for a meeting.`;
}

/** Under the Start button. */
export const CLOUD_CANCEL_NOTE = 'Cancel any time. You are back on Free with nothing lost.';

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
  `${formatWords(CLOUD_WORDS_INCLUDED)} words a month`,
];

/** The paywall's footnote, with the device's name ("iPad", "iPhone", "Mac", "computer"). */
export function paywallFootnote(deviceName: string): string {
  return `Cancel any time and you are back on Free with nothing lost. Audio stays on this ${deviceName} unless you choose Cloud for a meeting.`;
}

/**
 * The App Store service is purchase plumbing only: sync, the larger model and
 * word metering do not exist yet. Shown under the cloud switches, on the offer
 * card and on the paywall while that is true.
 * COPY PENDING PRODUCT SIGN-OFF.
 */
export const CLOUD_NOT_AVAILABLE_NOTE = 'Sync and the larger model are not available yet.';

/*
 * LEGAL COPY PENDING SIGN-OFF, and the two URLs below are PLACEHOLDERS on a
 * reserved `.invalid` domain: they open nothing. The owner replaces them with
 * the real Terms of Use (or Apple's standard EULA) and Privacy Policy pages
 * before Skjald Cloud is turned on. Apple requires both to be reachable from
 * the paywall of an app that sells an auto-renewing subscription.
 */
export const TERMS_OF_USE_URL = 'https://skjald.vaerksted.ai/terms.html';
export const PRIVACY_POLICY_URL = 'https://skjald.vaerksted.ai/privacy.html';

export const PAYWALL_LEGAL_LINKS: readonly { label: string; url: string }[] = [
  { label: 'Terms of Use', url: TERMS_OF_USE_URL },
  { label: 'Privacy Policy', url: PRIVACY_POLICY_URL },
];

/**
 * Apple's auto-renewing subscription disclosure, shown on the iOS paywall
 * (App Review guideline 3.1.2): what it is, when the Apple ID is charged, how
 * it renews and where it is cancelled. LEGAL COPY PENDING SIGN-OFF.
 */
export function subscriptionDisclosure(price: string | null): string[] {
  return [
    `Skjald Cloud is an auto-renewing monthly subscription${price ? ` at ${price} a month` : ''}.`,
    'Payment is charged to your Apple ID account when you confirm the purchase.',
    'The subscription renews automatically unless it is cancelled at least 24 hours before the end of the current period. Your account is charged for the renewal within 24 hours before the period ends.',
    'Manage or cancel it any time in Settings > Apple ID > Subscriptions.',
  ];
}

/**
 * What a card payment tells the buyer before they pay: the price is VAT-inclusive, where they pay, how it renews and where it
 * is cancelled. LEGAL COPY PENDING SIGN-OFF, like the App Store disclosure.
 */
export function cardDisclosure(price: string | null): string[] {
  return [
    `Skjald Cloud is a monthly subscription${price ? ` at ${price} a month` : ''}, including 25% Danish VAT.`,
    'You pay by card on Stripe\'s secure page, opened in your browser. Skjald never sees your card number.',
    'It renews every month until you cancel. Cancel any time under Manage billing; Skjald Cloud then runs to the end of the paid month.',
  ];
}

/** How a start attempt went, for the paywall: the outcome, or `failed` when the store errored. */
export type StartResult = StartOutcome | 'failed';

/** What the paywall says after a start attempt; null when it says nothing (started, or backed out). */
export function purchaseNotice(result: StartResult, billing: BillingKind = 'app-store'): string | null {
  switch (result) {
    case 'pending':
      return 'Waiting for approval. Skjald Cloud starts as soon as it is approved.';
    case 'in_browser':
      return 'Finish paying in your browser. Skjald Cloud starts here by itself as soon as the payment goes through.';
    case 'unverified':
      return 'The App Store could not confirm this purchase, so Skjald Cloud was not started.';
    case 'sign_in_required':
      return 'Sign in to Skjald Cloud first, on the Skjald Cloud page. Then you can start the plan.';
    case 'account_conflict':
      return entitlementErrorCopy('409');
    case 'failed':
      return billing === 'card'
        ? 'The payment page could not be opened. Check your connection and try again in a moment.'
        : 'Something went wrong with the App Store. Try again in a moment. If you were charged, Restore purchases on the Plan page brings Skjald Cloud back.';
    case 'started':
    case 'cancelled':
      return null;
  }
}

/** What the Plan page tells someone who tapped Restore purchases: the plan afterwards, or `failed`. */
export function restoreNotice(result: PlanKind | 'failed' | 'account_conflict', deviceName: string): string {
  switch (result) {
    case 'account_conflict':
      return entitlementErrorCopy('409');
    case 'cloud':
      return `Skjald Cloud is active on this ${deviceName}.`;
    case 'free':
      return 'No Skjald Cloud subscription was found for this Apple ID.';
    case 'failed':
      return 'Could not reach the App Store. Try again in a moment.';
  }
}

/**
 * The "Your plan" action while on Cloud. In-App Purchase cannot be cancelled
 * from inside the app, so through the App Store it opens Apple's subscription
 * management, and says so; the stand-in cancels locally.
 */
export function cancelAction(
  billing: BillingKind,
  autoRenews: boolean,
): { label: string; note: string | null } {
  if (billing === 'local') return { label: 'Cancel plan', note: null };
  if (billing === 'card') {
    return {
      label: 'Manage billing',
      note: 'Billing is managed on Stripe\'s page in your browser: cancel, change card, invoices. Skjald Cloud stays until the end of the paid month.',
    };
  }
  return {
    label: autoRenews ? 'Cancel plan' : 'Manage',
    note: 'Subscriptions bought in the app are managed with Apple, not here. This opens your subscriptions; Skjald Cloud stays until the end of the paid period.',
  };
}

/** The sheet header's mono line: "Free · 12 meetings", "Skjald Cloud · 1 meeting"; just the plan until the count is known. */
export function settingsPlanLine(plan: PlanKind, meetings: number | null): string {
  const name = plan === 'cloud' ? 'Skjald Cloud' : 'Free';
  if (meetings === null) return name;
  return `${name} · ${meetings} ${meetings === 1 ? 'meeting' : 'meetings'}`;
}
