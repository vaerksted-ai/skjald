/**
 * Settings > Account (pure copy and rules, tested without a DOM). The page reuses the Skjald Cloud
 * pieces (`CloudSignInRows`, `CloudAccountRow`, `CloudUsageMeter`, `CloudDeleteRow`); only what is
 * specific to the Account page lives here.
 */

/** The phrase typed to delete the cloud account. The service has no phrase check: this only enables the button. */
export const DELETE_ACCOUNT_PHRASE = 'delete account';

export function accountPhraseMatches(typed: string): boolean {
  return typed.trim().toLowerCase() === DELETE_ACCOUNT_PHRASE;
}

export const ACCOUNT_COPY = {
  signedOut:
    'An account lets a subscription and a free trial work on every device you sign in on. Skjald works without one: everything stays on this device until you choose Cloud.',
  signedIn: 'Your account belongs to Skjald Cloud. Plans and where meetings are processed are on the Skjald Cloud page.',
  beta: 'This device uses a beta key, not an account, so there is nothing to delete.',
  deleteBody:
    "The cloud erases your account, your plan's link to it and any meetings it still holds. Processing goes back to this device. Nothing on this device is lost.",
  /** Honest about what deletion does not do (known gaps). */
  deleteNotDone:
    'Deleting does not cancel an App Store subscription: cancel it in iOS Settings. If you signed in with Apple, Skjald asks Apple to remove the link from your Apple ID when the account is deleted. If that request cannot be made (the service is offline or Apple refuses, or you signed in on an older version of the app), the link stays and the account is still deleted: remove it under Settings > your name > Sign-In & Security > Sign in with Apple.',
} as const;

/** Description for the typed step of the delete dialog. */
export function deleteAccountTypeLine(): string {
  return `To go on, type ${DELETE_ACCOUNT_PHRASE} below.`;
}
