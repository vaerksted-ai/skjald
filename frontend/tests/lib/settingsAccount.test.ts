import { describe, expect, test } from 'bun:test';

import {
  ACCOUNT_COPY,
  DELETE_ACCOUNT_PHRASE,
  accountPhraseMatches,
  deleteAccountTypeLine,
} from '../../src/components/settings/account';

describe('delete account phrase', () => {
  test('matches the phrase, ignoring case and surrounding space, and nothing else', () => {
    expect(accountPhraseMatches('delete account')).toBe(true);
    expect(accountPhraseMatches('  Delete Account ')).toBe(true);
    expect(accountPhraseMatches('delete')).toBe(false);
    expect(accountPhraseMatches('delete everything')).toBe(false);
    expect(accountPhraseMatches('')).toBe(false);
  });

  test('the typed step names the phrase', () => {
    expect(deleteAccountTypeLine()).toContain(DELETE_ACCOUNT_PHRASE);
  });
});

describe('account copy stays honest', () => {
  test('says the Apple link and the App Store subscription are not handled by deletion', () => {
    expect(ACCOUNT_COPY.deleteNotDone).toContain('does not cancel an App Store subscription');
    expect(ACCOUNT_COPY.deleteNotDone).toContain('does not yet remove its link from your Apple ID');
  });

  test('promises nothing local is lost, and no sync or larger model', () => {
    expect(ACCOUNT_COPY.deleteBody).toContain('Nothing on this device is lost');
    const all = Object.values(ACCOUNT_COPY).join(' ').toLowerCase();
    expect(all).not.toContain('sync');
    expect(all).not.toContain('larger model');
  });
});
