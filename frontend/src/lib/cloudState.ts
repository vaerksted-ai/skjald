/**
 * Skjald Cloud mode: the pure rules (error classes, usage wording, the failure screens' copy).
 * Free of React and Tauri so they can be tested on their own. The numbers come from the core's
 * `api_cloud_status`; the error strings are the Rust `Display` text of a failed cloud call.
 */

export type CloudErrorKind =
  | 'no_plan'
  | 'quota'
  | 'capacity'
  | 'rate_limited'
  | 'offline'
  | 'sign_in_required'
  | 'upgrade_required'
  | 'other';

/**
 * Which kind of failure a cloud error message is. The core sends text, not codes, so this
 * matches the recognisable phrases (case-insensitive). Order matters: the exact sentences of
 * `CloudError`'s Display (src-tauri/src/cloud_processing.rs) come first, because
 * "needs a plan. Your free trial words are used up" contains "used up", which the looser
 * patterns below would read as an exhausted quota.
 */
export function classifyCloudError(message: string | null | undefined): CloudErrorKind {
  const text = (message ?? '').toLowerCase();
  if (!text) return 'other';
  if (/not signed in|sign in (again|first|to)|sign_in_required|session (has )?expired|please sign in/.test(text)) {
    return 'sign_in_required';
  }
  if (/upgrade_required|update skjald|newer version of skjald|app is too old|426/.test(text)) return 'upgrade_required';
  if (text.includes('needs a plan')) return 'no_plan';
  if (/words for this month are used up|hours for this month are used up/.test(text)) return 'quota';
  if (text.includes('is full for today')) return 'capacity';
  if (text.includes('asked us to wait')) return 'rate_limited';
  if (/quota|limit reached|(words|hours?) (used|included)|used (all|up)|exhausted|out of (words|hours|time)|402|insufficient/.test(text)) {
    return 'quota';
  }
  if (/no (active )?(plan|subscription|entitlement)|not subscribed|subscription (required|expired|has expired)|needs skjald cloud|requires skjald cloud|plan (required|expired)|entitlement|403/.test(text)) {
    return 'no_plan';
  }
  if (/rate.?limit|too many requests|429|slow down/.test(text)) return 'rate_limited';
  if (/busy|capacity|overloaded|unavailable|503|try again in a (few )?(minutes|moment)/.test(text)) return 'capacity';
  if (/offline|no internet|network|connection|could not reach|unreachable|timed? ?out|dns|failed to connect/.test(text)) {
    return 'offline';
  }
  return 'other';
}

export interface CloudTier {
  id: string;
  name: string;
  wordsPerPeriod: number;
}

export type SubscriptionState = 'active' | 'grace' | 'billing_retry' | 'expired' | 'revoked';

export interface CloudSubscription {
  status: SubscriptionState;
  /** ISO 8601. */
  expiresAt: string | null;
  willRenew: boolean;
}

export interface CloudUsage {
  words: number;
  limitWords: number;
  /** ISO 8601. */
  periodStart: string;
  /** ISO 8601. */
  periodEnd: string;
}

/** `api_cloud_status`, camelCase (contract-v3, "App-side seams"). */
export interface CloudStatus {
  signedIn: boolean;
  account: { email: string | null } | null;
  tier: CloudTier | null;
  subscription: CloudSubscription | null;
  usage: CloudUsage | null;
  trialWordsLeft: number | null;
  /** The organization whose contract pays for this account (billed by invoice); null for everyone else. */
  organization: { name: string; contractEnd: string | null } | null;
  /** The UUID the app passes to StoreKit so Apple's transactions are tied to this account. */
  appAccountToken: string | null;
  stale: boolean;
  error: string | null;
  serviceUrl: string | null;
  tokenKind: 'session' | 'static' | null;
}

/** "62,400": thousands grouped with commas (fixed, not locale-dependent). */
export function formatWordCount(words: number): string {
  return String(Math.max(0, Math.round(words))).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
}

/** "62,400 of 100,000 words this month" for the usage row's value. */
export function usageValue(usage: CloudUsage): string {
  return `${formatWordCount(usage.words)} of ${formatWordCount(usage.limitWords)} words this month`;
}

/** 0..1 for the bar; 0 when there is no limit. */
export function usageFraction(usage: CloudUsage | null): number {
  if (!usage || usage.limitWords <= 0) return 0;
  return Math.min(1, Math.max(0, usage.words / usage.limitWords));
}

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

/** "1 November" for an ISO instant (local day); empty when unreadable. */
export function formatPeriodDay(iso: string | null | undefined): string {
  if (!iso) return '';
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return '';
  return `${at.getDate()} ${MONTHS[at.getMonth()]}`;
}

/** The note under the usage bar: when it resets, or that the words are used. */
export function usageNote(usage: CloudUsage): string {
  const resets = formatPeriodDay(usage.periodEnd);
  const left = Math.max(0, usage.limitWords - usage.words);
  if (left <= 0) return resets ? `All words used. They come back on ${resets}.` : 'All words used this period.';
  return resets
    ? `${formatWordCount(left)} words left. Resets on ${resets}.`
    : `${formatWordCount(left)} words left this period.`;
}

/** "8,000 free words left" while a trial runs; null when there is none. */
export function trialLine(trialWordsLeft: number | null | undefined): string | null {
  if (trialWordsLeft == null || trialWordsLeft <= 0) return null;
  return `${formatWordCount(trialWordsLeft)} free words left`;
}

/** Whether the subscription still gives the plan (grace and billing retry still do). */
export function subscriptionIsLive(subscription: CloudSubscription | null | undefined): boolean {
  return !!subscription && ['active', 'grace', 'billing_retry'].includes(subscription.status);
}

/** The tier of accounts billed outside the stores (the service puts a whole email domain on it): no subscription. */
export const ENTERPRISE_TIER_ID = 'enterprise';

/** On Enterprise: billed by the organisation, not through the App Store or a card. */
export function isEnterprise(status: CloudStatus | null | undefined): boolean {
  return !!status && status.signedIn && status.tier?.id === ENTERPRISE_TIER_ID;
}

/** On a paid tier right now: a live subscription, or Enterprise (which has none). */
export function hasCloudPlan(status: CloudStatus | null | undefined): boolean {
  return !!status && status.signedIn && !!status.tier && (subscriptionIsLive(status.subscription) || isEnterprise(status));
}

/** Whether Cloud can be used now: a plan, words left in the trial, or a beta key. */
export function canUseCloud(status: CloudStatus | null | undefined): boolean {
  if (!status || !status.signedIn) return false;
  return status.tokenKind === 'static' || hasCloudPlan(status) || (status.trialWordsLeft ?? 0) > 0;
}

/** The tier's words in one phrase: "100,000 words a month". */
export function tierWordsLine(tier: Pick<CloudTier, 'wordsPerPeriod'> | null | undefined): string | null {
  if (!tier || tier.wordsPerPeriod <= 0) return null;
  return `${formatWordCount(tier.wordsPerPeriod)} words a month`;
}

/** What the plan row says about the account: "Not signed in", "Starter", "Free trial". */
export function cloudConnectionLine(status: CloudStatus | null): string {
  if (!status || !status.signedIn) return 'Not signed in';
  if (status.tokenKind === 'static') return 'Beta key';
  if (status.stale) return 'Signed in, usage may be out of date';
  if (hasCloudPlan(status)) return `${status.tier?.name ?? 'Skjald Cloud'} plan`;
  if ((status.trialWordsLeft ?? 0) > 0) return 'Free trial';
  return 'Signed in, no plan';
}

/** The account's renewal or expiry line; null without a subscription. */
export function subscriptionLine(subscription: CloudSubscription | null | undefined): string | null {
  if (!subscription) return null;
  const day = formatPeriodDay(subscription.expiresAt);
  switch (subscription.status) {
    case 'active':
      return day ? (subscription.willRenew ? `Renews on ${day}` : `Ends on ${day}, does not renew`) : null;
    case 'grace':
      return 'Payment did not go through. Apple is still trying, and the plan stays on for now.';
    case 'billing_retry':
      return 'Payment did not go through. Check your payment method in iOS Settings.';
    case 'expired':
      return day ? `Ended on ${day}` : 'Ended';
    case 'revoked':
      return 'Refunded. The plan has ended.';
  }
}

/** Where a recording is when `cloud` is chosen. */
export type CloudStage = 'uploading' | 'transcribing' | 'writing';

export const CLOUD_STAGE_LINES: Record<CloudStage, string> = {
  uploading: 'Sending the recording…',
  transcribing: 'Listening back in the cloud…',
  writing: 'Writing it up…',
};

/** "Uploading 42%" caption from bytes; null when the total is unknown (indeterminate). */
export function uploadProgress(sent: number | null | undefined, total: number | null | undefined): number | null {
  if (sent == null || total == null || total <= 0) return null;
  return Math.min(1, Math.max(0, sent / total));
}

export type CloudFailureAction = 'buy' | 'sign_in' | 'wait' | 'retry' | 'keep';

export interface CloudFailureCopy {
  title: string;
  body: string;
  /** The primary action. The glass one beside it is always "Keep the recording and try later". */
  primary: { action: CloudFailureAction; label: string } | null;
}

/** The failure screen per class. `resets` is the period's last day ("1 November") when known. */
export function cloudFailureCopy(kind: CloudErrorKind, resets = ''): CloudFailureCopy {
  switch (kind) {
    case 'no_plan':
      return {
        title: 'Cloud processing needs a Skjald Cloud plan.',
        body: 'Your recording is kept. Start or renew the plan, then it can be written up.',
        primary: { action: 'buy', label: 'Start Skjald Cloud' },
      };
    case 'quota':
      return {
        title: 'This period’s cloud words are used.',
        body: `Your recording is kept. ${resets ? `The words come back on ${resets}.` : 'The words come back when the period resets.'}`,
        primary: { action: 'wait', label: 'Keep it for later' },
      };
    case 'sign_in_required':
      return {
        title: 'Sign in to use Skjald Cloud.',
        body: 'Your recording is kept. Sign in again, then it can be written up.',
        primary: { action: 'sign_in', label: 'Sign in' },
      };
    case 'upgrade_required':
      return {
        title: 'Update Skjald to use the cloud.',
        body: 'Your recording is kept. This version is too old for Skjald Cloud. Update Skjald, then it can be written up.',
        primary: null,
      };
    case 'capacity':
      return {
        title: 'The cloud is busy right now.',
        body: 'Your recording is kept. Try again in a few minutes.',
        primary: { action: 'retry', label: 'Try again' },
      };
    case 'rate_limited':
      return {
        title: 'Too many requests at once.',
        body: 'Your recording is kept. Wait a minute, then try again.',
        primary: { action: 'retry', label: 'Try again' },
      };
    case 'offline':
      return {
        title: 'No connection to the cloud.',
        body: 'Your recording is kept. Try again when you are online.',
        primary: { action: 'retry', label: 'Try again' },
      };
    default:
      return {
        title: 'The cloud could not write it up.',
        body: 'Your recording is kept.',
        primary: { action: 'retry', label: 'Try again' },
      };
  }
}

/** The calm line on the recording screen in cloud mode (no live transcript). */
export const CLOUD_RECORDING_LINE = 'Recording. It is written up after you stop, in the cloud.';

/** True when a message from a failed call is cloud-shaped enough to use the cloud failure screen. */
export function isCloudProcessing(effective: string | null | undefined): boolean {
  return effective === 'cloud';
}

/**
 * Which stage a cloud run is in, from what the core reports. `uploadFraction` comes from the
 * optional `cloud-upload-progress` event (null: no event seen). While nothing says otherwise the
 * recording is being sent; once the transcript covers the audio the outcome is being written.
 */
export function cloudStageFor(input: {
  uploadFraction: number | null;
  transcribedUntil: number | null;
  audioDuration: number | null;
  sawTranscript: boolean;
}): CloudStage {
  const { uploadFraction, transcribedUntil, audioDuration, sawTranscript } = input;
  const covered =
    audioDuration != null && audioDuration > 0 && transcribedUntil != null && transcribedUntil >= audioDuration - 1;
  if (covered) return 'writing';
  if (sawTranscript || (transcribedUntil ?? 0) > 0) return 'transcribing';
  if (uploadFraction != null && uploadFraction >= 1) return 'transcribing';
  return 'uploading';
}

/** Cancel is offered while the recording is going up or being listened to; once it is being written up it is nearly done. */
export function canCancelCloud(stage: CloudStage): boolean {
  return stage === 'uploading' || stage === 'transcribing';
}

export const CLOUD_CANCELLED_COPY = {
  title: 'Cancelled.',
  body: 'Nothing was used from your plan, and the cloud deleted what it had. Your recording is kept.',
} as const;

/** "Sending the recording… 42%" when the size is known. */
export function cloudStageText(stage: CloudStage, uploadFraction: number | null): string {
  const base = CLOUD_STAGE_LINES[stage];
  if (stage !== 'uploading' || uploadFraction == null) return base;
  return `${base.replace('…', '')} ${Math.round(uploadFraction * 100)}%`;
}

/** One line for the developer panel: what this app is signed in to and as what. */
export function cloudDevLine(status: CloudStatus | null | undefined): string {
  if (!status) return 'Not read yet';
  if (!status.signedIn) return status.error ? `Not signed in: ${status.error}` : 'Not signed in';
  const kind = status.tokenKind === 'static' ? 'beta key' : (status.account?.email ?? 'account');
  const tier = status.tier ? `tier ${status.tier.id}` : 'no tier';
  const where = status.serviceUrl ? ` at ${status.serviceUrl.replace(/^https?:\/\//, '')}` : '';
  return `${status.stale ? 'Offline, last known: ' : ''}${kind}, ${tier}${where}`;
}

/** The first ISO instant in an error message ("... come back on 2026-11-01T00:00:00Z"), as a day; '' when none. */
export function resetsFromError(message: string | null | undefined): string {
  const match = /\d{4}-\d{2}-\d{2}T[\d:.]+(?:Z|[+-]\d{2}:?\d{2})?/.exec(message ?? '');
  return match ? formatPeriodDay(match[0]) : '';
}

export type AuthErrorKind =
  | 'wrong_code'
  | 'too_many_attempts'
  | 'rate_limited'
  | 'offline'
  | 'bad_email'
  | 'no_address'
  | 'update_needed'
  | 'service_error'
  | 'other';

/**
 * Which sign-in failure a message from `api_cloud_email_*` is. The wording of the core is not pinned, so it matches phrases.
 * `no_address` is the core's `NotAvailable` ("Cloud processing is not available yet."): a sign-in route is called
 * with no service address, which happens in a build made without `SKJALD_CLOUD_URL`. The service's own refusals arrive as
 * "The cloud service answered with an error: ..."; the specific ones (wrong code, no connection) are matched first.
 */
export function classifyAuthError(message: string | null | undefined): AuthErrorKind {
  const text = (message ?? '').toLowerCase();
  if (!text) return 'other';
  if (/too many (wrong )?(attempts|tries)|no attempts left|locked/.test(text)) return 'too_many_attempts';
  if (/rate.?limit|too many (requests|codes|emails)|429|wait a (minute|moment)|asked us to wait/.test(text)) return 'rate_limited';
  if (/invalid email|not a valid email|valid email address|email.*(invalid|malformed)/.test(text)) return 'bad_email';
  if (/not available yet|no (skjald )?cloud address/.test(text)) return 'no_address';
  if (/upgrade_required|update skjald|newer version of skjald|app is too old|426/.test(text)) return 'update_needed';
  if (/wrong|incorrect|invalid|expired|not right|401/.test(text)) return 'wrong_code';
  if (/offline|no internet|network|connection|could not reach|unreachable|timed? ?out|dns|failed to connect/.test(text)) return 'offline';
  if (/answered with an error|\bhttp [45]\d\d\b|server error/.test(text)) return 'service_error';
  return 'other';
}

export const AUTH_ERROR_COPY: Record<AuthErrorKind, string> = {
  wrong_code: 'That code is not right, or it has expired. Check it, or ask for a new one.',
  too_many_attempts: 'Too many wrong codes. Ask for a new code.',
  rate_limited: 'Too many tries. Wait a minute, then try again.',
  offline: 'No connection to Skjald Cloud. Try again when you are online.',
  bad_email: 'That does not look like an email address.',
  no_address: 'This version of Skjald was built without a Skjald Cloud address, so it cannot sign in. Install a newer build.',
  update_needed: 'This version of Skjald is too old for Skjald Cloud. Update Skjald, then try again.',
  service_error: 'Skjald Cloud answered with an error. Try again in a few minutes.',
  other: 'Could not sign in. Try again.',
};

/** A plain check before a code is sent: one "@", something either side, a dot in the domain. */
export function looksLikeEmail(value: string): boolean {
  return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(value.trim());
}

/** Only digits, at most six: what the code field keeps while typing or pasting. */
export function sanitizeCode(value: string): string {
  return value.replace(/\D/g, '').slice(0, 6);
}

/** Whether the service refused a transaction because another account owns it (HTTP 409). */
export function isEntitlementConflict(message: string | null | undefined): boolean {
  return /409|another (skjald )?account|already (used|bound|belongs|registered)|other account/i.test(message ?? '');
}

/** What a purchase refusal says. A 409 means the Apple transaction already belongs to someone else. */
export function entitlementErrorCopy(message: string | null | undefined): string {
  if (isEntitlementConflict(message)) {
    return 'This purchase is already used by another Skjald account. Sign in to that account, or contact support.';
  }
  return 'The purchase went through, but Skjald Cloud could not be told about it yet. Try Restore purchases.';
}

/** Sign in with Apple exists on iPhone and iPad only (the core refuses elsewhere). */
export function appleSignInAvailable(device: 'iphone' | 'ipad' | 'mac' | 'other'): boolean {
  return device === 'iphone' || device === 'ipad';
}

/**
 * A purchase needs an account: Apple's transaction is tied to it by `appAccountToken`. Returns
 * the token to pass to StoreKit, or null when nobody is signed in (sign in first).
 */
export function purchaseTokenFor(status: CloudStatus | null | undefined): string | null {
  if (!status || !status.signedIn || status.tokenKind === 'static') return null;
  return status.appAccountToken || null;
}

/** What "Sign out" and "Delete" tell the person, from the core's delete answer. */
export function deleteAccountNotice(result: { serviceDeleted: boolean; message: string | null }): string {
  if (result.serviceDeleted) return 'Your cloud account and its data were deleted.';
  return result.message ?? 'Signed out here. The service could not be reached, so its copy was not deleted yet.';
}
