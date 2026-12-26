import { describe, expect, test } from 'bun:test';

import { languageNames, MEETING_LANGUAGES, shownLanguages } from '../../src/lib/meetingLanguage';
import {
  hardToHear,
  longNotice,
  deviceLoadNotice,
  longRecording,
  noisyNotice,
  STORAGE_LOW_BYTES,
  storageLow,
  storageNotice,
} from '../../src/lib/recordingNotices';

const MB = 1024 * 1024;

describe('language of this meeting', () => {
  test('menu copy is the prototype', () => {
    expect(MEETING_LANGUAGES.map((o) => o.label)).toEqual(['Auto-detect', 'Dansk', 'English', 'Deutsch']);
    expect(MEETING_LANGUAGES[0].sub(['da', 'en'])).toBe('Follows whoever speaks. Now hearing Danish and English.');
    expect(MEETING_LANGUAGES[0].sub([])).toBe('Follows whoever speaks.');
    expect(MEETING_LANGUAGES[3].sub([])).toBe('Everything is read as German.');
  });
  test('names', () => {
    expect(languageNames(['da', 'en', 'de'])).toBe('Danish, English and German');
    expect(languageNames(['fr'])).toBe('FR');
  });
  test('the label follows the choice, or what is heard on Auto', () => {
    expect(shownLanguages('auto', ['da', 'en'])).toEqual(['da', 'en']);
    expect(shownLanguages('de', ['da', 'en'])).toEqual(['de']);
  });
});

describe('recovery notices while recording', () => {
  test('storage shows under the threshold only, and never when unknown', () => {
    expect(storageLow(null)).toBe(false);
    expect(storageLow(STORAGE_LOW_BYTES)).toBe(false);
    expect(storageLow(STORAGE_LOW_BYTES - 1)).toBe(true);
  });
  test('storage copy', () => {
    const n = storageNotice(72 * MB, 'phone');
    expect(n.tag).toBe('Storage almost full');
    expect(n.title).toBe('About 12 minutes left');
    expect(n.body).toBe('Recording stops when the phone is full. Free up 1.9 GB, or move older audio off the phone.');
    expect([n.primary, n.secondary]).toEqual(['Manage storage', 'Keep recording']);
  });
  test('hard to hear needs most of the last four lines unsure', () => {
    expect(hardToHear([0.3, 0.2, 0.9])).toBe(false);
    expect(hardToHear([0.9, 0.3, 0.2, 0.4])).toBe(true);
    expect(hardToHear([0.3, 0.2, 0.9, 0.95])).toBe(false);
    expect(hardToHear([null, 0.3, 0.2, 0.4, 0.1])).toBe(true);
    expect(noisyNotice('phone').body).toBe(
      'Move the phone closer to whoever is speaking. A larger model helps with hard audio.',
    );
  });
  test('two hours in', () => {
    expect(longRecording(7199)).toBe(false);
    expect(longRecording(7200)).toBe(true);
    expect(longNotice(0.23, 'phone').body).toBe(
      'Battery is at 23%. Long recordings are saved in chunks, so nothing is lost if the phone dies.',
    );
    expect(longNotice(null, 'Mac').body).toBe('Long recordings are saved in chunks, so nothing is lost if the Mac dies.');
  });

  test('says the same as the native app when the phone is hot or in Low Power Mode', () => {
    expect(deviceLoadNotice(true, 'phone').title).toBe('The phone is hot');
    expect(deviceLoadNotice(false, 'iPad').tag).toBe('Low Power Mode');
  });
});
