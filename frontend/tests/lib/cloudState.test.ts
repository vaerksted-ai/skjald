import { describe, expect, test } from 'bun:test';

import {
  AUTH_ERROR_COPY,
  type AuthErrorKind,
  type CloudErrorKind,
  type CloudStatus,
  appleSignInAvailable,
  canCancelCloud,
  canUseCloud,
  classifyAuthError,
  classifyCloudError,
  cloudConnectionLine,
  isEnterprise,
  cloudDevLine,
  cloudFailureCopy,
  deleteAccountNotice,
  entitlementErrorCopy,
  formatWordCount,
  hasCloudPlan,
  isEntitlementConflict,
  looksLikeEmail,
  purchaseTokenFor,
  resetsFromError,
  sanitizeCode,
  subscriptionLine,
  tierWordsLine,
  trialLine,
  uploadProgress,
  usageFraction,
  usageNote,
  usageValue,
} from '../../src/lib/cloudState';

const usage = { words: 62400, limitWords: 100000, periodStart: '2026-10-01T00:00:00Z', periodEnd: '2026-11-01T12:00:00Z' };
const tier = { id: 'starter', name: 'Starter', wordsPerPeriod: 100000 };
const subscription = { status: 'active' as const, expiresAt: '2026-11-01T12:00:00Z', willRenew: true };
const signedIn: CloudStatus = {
  signedIn: true,
  account: { email: 'a@b.dk' },
  tier,
  subscription,
  usage,
  trialWordsLeft: null,
  organization: null,
  appAccountToken: '11111111-2222-3333-4444-555555555555',
  stale: false,
  error: null,
  serviceUrl: 'http://localhost:8787',
  tokenKind: 'session',
};
const signedOut: CloudStatus = { ...signedIn, signedIn: false, account: null, tier: null, subscription: null, usage: null, appAccountToken: null, tokenKind: null };

describe('classifyCloudError', () => {
  test.each<[string, CloudErrorKind]>([
    ['Cloud quota exhausted for this period', 'quota'],
    ['You have used all your words', 'quota'],
    ['No active plan. Start Skjald Cloud.', 'no_plan'],
    ['subscription expired', 'no_plan'],
    ['Rate limited, slow down', 'rate_limited'],
    ['HTTP 429', 'rate_limited'],
    ['The service is busy (at capacity)', 'capacity'],
    ['503 Service Unavailable', 'capacity'],
    ['You appear to be offline', 'offline'],
    ['could not reach the cloud: connection refused', 'offline'],
    ['Skjald Cloud is not signed in.', 'sign_in_required'],
    ['Your session has expired. Sign in again.', 'sign_in_required'],
    ['upgrade_required: this version is too old', 'upgrade_required'],
    ['Update Skjald to keep using Skjald Cloud.', 'upgrade_required'],
    ['something odd', 'other'],
    ['', 'other'],
  ])('%s -> %s', (message, kind) => {
    expect(classifyCloudError(message)).toBe(kind);
  });
  test('null and undefined are other', () => {
    expect(classifyCloudError(null)).toBe('other');
    expect(classifyCloudError(undefined)).toBe('other');
  });
});

describe('words wording', () => {
  test('grouping', () => {
    expect(formatWordCount(0)).toBe('0');
    expect(formatWordCount(8000)).toBe('8,000');
    expect(formatWordCount(1234567)).toBe('1,234,567');
    expect(formatWordCount(-5)).toBe('0');
  });
  test('value, fraction and note', () => {
    expect(usageValue(usage)).toBe('62,400 of 100,000 words this month');
    expect(usageFraction(usage)).toBeCloseTo(0.624);
    expect(usageFraction(null)).toBe(0);
    expect(usageFraction({ ...usage, limitWords: 0 })).toBe(0);
    expect(usageFraction({ ...usage, words: 999999 })).toBe(1);
    expect(usageNote(usage)).toMatch(/^37,600 words left\. Resets on \d+ (October|November)\.$/);
    expect(usageNote({ ...usage, words: 100000 })).toMatch(/^All words used\./);
  });
  test('no hours anywhere', () => {
    const all = [usageValue(usage), usageNote(usage), trialLine(8000), cloudConnectionLine(signedIn), tierWordsLine(tier)].join(' ');
    expect(all).not.toMatch(/\bh\b|hour|min\b/i);
  });
  test('trial line', () => {
    expect(trialLine(null)).toBeNull();
    expect(trialLine(0)).toBeNull();
    expect(trialLine(8000)).toBe('8,000 free words left');
  });
  test('tier words', () => {
    expect(tierWordsLine(tier)).toBe('100,000 words a month');
    expect(tierWordsLine(null)).toBeNull();
    expect(tierWordsLine({ wordsPerPeriod: 0 })).toBeNull();
  });
  test('Enterprise is a plan with no subscription, and is billed outside the app', () => {
    const enterprise: CloudStatus = { ...signedIn, tier: { id: 'enterprise', name: 'Enterprise', wordsPerPeriod: 5_000_000 }, subscription: null };
    expect(isEnterprise(enterprise)).toBe(true);
    expect(hasCloudPlan(enterprise)).toBe(true);
    expect(canUseCloud(enterprise)).toBe(true);
    expect(cloudConnectionLine(enterprise)).toBe('Enterprise plan');
    // A tier with no subscription is not a plan unless it is Enterprise, and signed out is neither.
    expect(hasCloudPlan({ ...enterprise, tier: { id: 'personal', name: 'Personal Cloud', wordsPerPeriod: 100000 } })).toBe(false);
    expect(isEnterprise({ ...enterprise, signedIn: false })).toBe(false);
    expect(isEnterprise(null)).toBe(false);
  });
  test('connection line', () => {
    expect(cloudConnectionLine(null)).toBe('Not signed in');
    expect(cloudConnectionLine(signedOut)).toBe('Not signed in');
    expect(cloudConnectionLine(signedIn)).toBe('Starter plan');
    expect(cloudConnectionLine({ ...signedIn, tier: null, subscription: null, trialWordsLeft: 5000 })).toBe('Free trial');
    expect(cloudConnectionLine({ ...signedIn, tier: null, subscription: null })).toBe('Signed in, no plan');
    expect(cloudConnectionLine({ ...signedIn, stale: true })).toMatch(/out of date/);
    expect(cloudConnectionLine({ ...signedIn, tokenKind: 'static' })).toBe('Beta key');
  });
});

describe('status to UI', () => {
  test('plan and use', () => {
    expect(hasCloudPlan(signedIn)).toBe(true);
    expect(hasCloudPlan({ ...signedIn, subscription: { ...subscription, status: 'grace' } })).toBe(true);
    expect(hasCloudPlan({ ...signedIn, subscription: { ...subscription, status: 'expired' } })).toBe(false);
    expect(hasCloudPlan({ ...signedIn, subscription: { ...subscription, status: 'revoked' } })).toBe(false);
    expect(hasCloudPlan(signedOut)).toBe(false);
    expect(canUseCloud(signedIn)).toBe(true);
    expect(canUseCloud(signedOut)).toBe(false);
    expect(canUseCloud({ ...signedIn, tier: null, subscription: null, trialWordsLeft: 100 })).toBe(true);
    expect(canUseCloud({ ...signedIn, tier: null, subscription: null, trialWordsLeft: 0 })).toBe(false);
    expect(canUseCloud({ ...signedIn, tier: null, subscription: null, tokenKind: 'static' })).toBe(true);
  });
  test('subscription line', () => {
    expect(subscriptionLine(null)).toBeNull();
    expect(subscriptionLine(subscription)).toMatch(/^Renews on \d+ (October|November)$/);
    expect(subscriptionLine({ ...subscription, willRenew: false })).toMatch(/^Ends on .*does not renew$/);
    expect(subscriptionLine({ ...subscription, status: 'billing_retry' })).toMatch(/payment method/);
    expect(subscriptionLine({ ...subscription, status: 'revoked' })).toMatch(/Refunded/);
  });
  test('Apple sign-in only on iPhone and iPad', () => {
    expect(appleSignInAvailable('iphone')).toBe(true);
    expect(appleSignInAvailable('ipad')).toBe(true);
    expect(appleSignInAvailable('mac')).toBe(false);
    expect(appleSignInAvailable('other')).toBe(false);
  });
  test('purchase token needs a session', () => {
    expect(purchaseTokenFor(signedIn)).toBe('11111111-2222-3333-4444-555555555555');
    expect(purchaseTokenFor(signedOut)).toBeNull();
    expect(purchaseTokenFor({ ...signedIn, tokenKind: 'static' })).toBeNull();
    expect(purchaseTokenFor({ ...signedIn, appAccountToken: null })).toBeNull();
    expect(purchaseTokenFor(null)).toBeNull();
  });
  test('delete notice', () => {
    expect(deleteAccountNotice({ serviceDeleted: true, message: null })).toMatch(/deleted/);
    expect(deleteAccountNotice({ serviceDeleted: false, message: 'Offline.' })).toBe('Offline.');
  });
});

describe('sign-in copy', () => {
  test.each<[string, AuthErrorKind]>([
    ['That code is wrong or has expired.', 'wrong_code'],
    ['Invalid code', 'wrong_code'],
    ['Too many attempts. Ask for a new code.', 'too_many_attempts'],
    ['Wrong code, 3 attempts left', 'wrong_code'],
    ['Rate limited: try again in a minute', 'rate_limited'],
    ['HTTP 429', 'rate_limited'],
    ['Could not reach Skjald Cloud: connection refused', 'offline'],
    ['That is not a valid email address', 'bad_email'],
    ['', 'other'],
    ['boom', 'other'],
  ])('%s -> %s', (message, kind) => expect(classifyAuthError(message)).toBe(kind));
  test('every kind has copy', () => {
    for (const k of ['wrong_code', 'too_many_attempts', 'rate_limited', 'offline', 'bad_email', 'other'] as const) {
      expect(AUTH_ERROR_COPY[k].length).toBeGreaterThan(10);
    }
  });
  test('email and code input', () => {
    expect(looksLikeEmail('a@b.dk')).toBe(true);
    expect(looksLikeEmail(' a@b.dk ')).toBe(true);
    expect(looksLikeEmail('a@b')).toBe(false);
    expect(looksLikeEmail('nope')).toBe(false);
    expect(sanitizeCode('12 34-56789')).toBe('123456');
    expect(sanitizeCode('abc')).toBe('');
  });
  test('a 409 is said plainly', () => {
    expect(isEntitlementConflict('409 already used by another account')).toBe(true);
    expect(isEntitlementConflict('boom')).toBe(false);
    expect(entitlementErrorCopy('409')).toMatch(/already used by another Skjald account/);
    expect(entitlementErrorCopy('boom')).toMatch(/Restore purchases/);
  });
});

describe('upload progress', () => {
  test('fraction, or null when unknown', () => {
    expect(uploadProgress(50, 200)).toBe(0.25);
    expect(uploadProgress(null, 200)).toBeNull();
    expect(uploadProgress(10, 0)).toBeNull();
    expect(uploadProgress(300, 200)).toBe(1);
  });
});

describe('cloudFailureCopy', () => {
  test('each class has the right action', () => {
    expect(cloudFailureCopy('no_plan').primary?.action).toBe('buy');
    expect(cloudFailureCopy('quota', '1 November').body).toContain('1 November');
    expect(cloudFailureCopy('quota').primary?.action).toBe('wait');
    for (const k of ['capacity', 'rate_limited', 'offline', 'other'] as const) {
      expect(cloudFailureCopy(k).primary?.action).toBe('retry');
    }
    expect(cloudFailureCopy('sign_in_required').primary?.action).toBe('sign_in');
    expect(cloudFailureCopy('upgrade_required').primary).toBeNull();
    expect(cloudFailureCopy('upgrade_required').title).toBe('Update Skjald to use the cloud.');
    expect(cloudFailureCopy('quota').title).toMatch(/words/);
  });
  test('the recording is kept on every failure', () => {
    for (const k of ['no_plan', 'quota', 'capacity', 'rate_limited', 'offline', 'sign_in_required', 'upgrade_required', 'other'] as const) {
      expect(cloudFailureCopy(k).body).toContain('recording is kept');
    }
  });
  test('when the words come back, from the error', () => {
    expect(resetsFromError('Your words are used up. They return at 2026-11-01T12:00:00Z.')).toMatch(/^\d+ (October|November)$/);
    expect(resetsFromError('no date here')).toBe('');
    expect(resetsFromError(null)).toBe('');
  });
  test('cancel is offered while sending or listening, not while writing', () => {
    expect(canCancelCloud('uploading')).toBe(true);
    expect(canCancelCloud('transcribing')).toBe(true);
    expect(canCancelCloud('writing')).toBe(false);
  });
});

import { cloudStageFor, cloudStageText } from '../../src/lib/cloudState';

describe('cloudStageFor', () => {
  const base = { uploadFraction: null, transcribedUntil: null, audioDuration: 600, sawTranscript: false };
  test('stages in order', () => {
    expect(cloudStageFor(base)).toBe('uploading');
    expect(cloudStageFor({ ...base, uploadFraction: 0.4 })).toBe('uploading');
    expect(cloudStageFor({ ...base, uploadFraction: 1 })).toBe('transcribing');
    expect(cloudStageFor({ ...base, transcribedUntil: 120 })).toBe('transcribing');
    expect(cloudStageFor({ ...base, transcribedUntil: 600 })).toBe('writing');
  });
  test('text carries the percentage only while uploading', () => {
    expect(cloudStageText('uploading', null)).toBe('Sending the recording…');
    expect(cloudStageText('uploading', 0.424)).toBe('Sending the recording 42%');
    expect(cloudStageText('writing', 0.5)).toBe('Writing it up…');
  });
});

// The sentences the Rust core really produces (CloudError's Display, cloud_processing.rs, and the
// sign-in / entitlement texts of cloud_account.rs). If one of these changes there, this must too.
describe('classifyCloudError against the real Rust messages', () => {
  const cases: Array<[string, CloudErrorKind]> = [
    ['Skjald Cloud needs a plan. Your free words are used up.', 'no_plan'],
    ["Your plan's words for this month are used up. The recording stays on this device.", 'quota'],
    ['Skjald Cloud is full for today. Try again tomorrow, or process this one on the device.', 'capacity'],
    ['Skjald Cloud asked us to wait. Try again in 30 seconds.', 'rate_limited'],
    ['Could not reach Skjald Cloud: error sending request for url (https://x/v1/jobs)', 'offline'],
    ['Skjald Cloud is not signed in.', 'sign_in_required'],
    ['Sign in to use Skjald Cloud', 'sign_in_required'],
    ['Update Skjald to keep using Cloud', 'upgrade_required'],
    // The older sentences, still sent by builds that have not been updated.
    ['Skjald Cloud needs a plan. Your free trial hours are used up.', 'no_plan'],
    ["Your cloud plan's hours for this month are used up. The recording stays on this device.", 'quota'],
  ];
  for (const [message, kind] of cases) {
    test(`${kind}: ${message.slice(0, 40)}`, () => expect(classifyCloudError(message)).toBe(kind));
  }
  test('the sign-in and purchase refusals', () => {
    expect(classifyAuthError('That code is not right, or it has expired.')).toBe('wrong_code');
    expect(classifyAuthError('Skjald Cloud asked us to wait. Try again in 30 seconds.')).toBe('rate_limited');
    expect(classifyAuthError('Could not reach Skjald Cloud: error sending request')).toBe('offline');
    expect(isEntitlementConflict('This subscription is already in use on another account.')).toBe(true);
    expect(isEntitlementConflict('This purchase could not be verified.')).toBe(false);
  });
});

describe('cloudDevLine', () => {
  test('says what it is signed in to and as what', () => {
    expect(cloudDevLine({ ...signedIn, tokenKind: 'static', serviceUrl: 'http://localhost:8787' })).toBe('beta key, tier starter at localhost:8787');
    expect(cloudDevLine({ ...signedIn, tier: null, serviceUrl: 'https://cloud.example.com' })).toBe('a@b.dk, no tier at cloud.example.com');
  });
  test('says when it is offline or signed out, with the reason', () => {
    expect(cloudDevLine({ ...signedIn, stale: true, serviceUrl: null })).toBe('Offline, last known: a@b.dk, tier starter');
    expect(cloudDevLine({ ...signedOut, error: 'Skjald Cloud is not signed in.' })).toBe('Not signed in: Skjald Cloud is not signed in.');
    expect(cloudDevLine(signedOut)).toBe('Not signed in');
    expect(cloudDevLine(null)).toBe('Not read yet');
  });
});
