import { describe, expect, test } from 'bun:test';

import {
  RETENTION_OPTIONS,
  formatBytes,
  hasImpact,
  holdCandidates,
  holdDescription,
  impactHeading,
  nextLine,
  parseRetentionPeriod,
  storageLine,
} from '../../src/components/settings/retention';

// Local noon, so the day is the same in every time zone.
const AUG_12 = new Date(2026, 7, 12, 12).toISOString();
const JULY_28 = new Date(2026, 6, 28, 12).toISOString();

describe('retention chips', () => {
  test('are the design order and labels', () => {
    expect(RETENTION_OPTIONS.map((o) => o.label)).toEqual(['7 days', '30 days', '90 days', 'Keep']);
  });

  test('parse only the periods the backend knows', () => {
    expect(parseRetentionPeriod('30d')).toBe('30d');
    expect(parseRetentionPeriod('keep')).toBe('keep');
    expect(parseRetentionPeriod('never')).toBeNull();
    expect(parseRetentionPeriod('')).toBeNull();
  });
});

describe('nextLine', () => {
  test('the prototype sentence, with the real count and day', () => {
    expect(nextLine({ audio: '30d', text: 'keep', nextCount: 3, nextDate: AUG_12 })).toBe(
      '3 recordings go on 12 August; transcripts are kept. Sessions on hold are skipped.',
    );
  });

  test('one recording goes, it does not "go"', () => {
    expect(nextLine({ audio: '7d', text: '90d', nextCount: 1, nextDate: AUG_12 })).toBe(
      '1 recording goes on 12 August; transcripts after 90 days. Sessions on hold are skipped.',
    );
  });

  test('nothing scheduled when both are Keep', () => {
    expect(nextLine({ audio: 'keep', text: 'keep', nextCount: 0, nextDate: null })).toBe(
      'Nothing is scheduled. Everything stays until you delete it.',
    );
  });

  test('a text-only schedule says the recordings are kept', () => {
    expect(nextLine({ audio: 'keep', text: '30d', nextCount: 0, nextDate: null })).toBe(
      'Recordings are kept; transcripts after 30 days. Sessions on hold are skipped.',
    );
  });

  test('a schedule with nothing due yet does not invent a day', () => {
    expect(nextLine({ audio: '30d', text: 'keep', nextCount: 0, nextDate: null })).toBe(
      'No recording is due yet; transcripts are kept. Sessions on hold are skipped.',
    );
  });
});

describe('impact', () => {
  test('hasImpact is false only when nothing would go', () => {
    expect(hasImpact({ sessions: 0, recordings: 0 })).toBe(false);
    expect(hasImpact({ sessions: 0, recordings: 1 })).toBe(true);
    expect(hasImpact({ sessions: 2, recordings: 0 })).toBe(true);
  });

  test('the heading names what goes, in the right number', () => {
    expect(impactHeading({ sessions: 12, recordings: 3 })).toBe('Delete 12 sessions and 3 recordings now?');
    expect(impactHeading({ sessions: 1, recordings: 0 })).toBe('Delete 1 session now?');
    expect(impactHeading({ sessions: 0, recordings: 1 })).toBe('Delete 1 recording now?');
  });
});

describe('storage', () => {
  test('sizes', () => {
    expect(formatBytes(0)).toBe('1 MB');
    expect(formatBytes(312 * 1024 ** 2)).toBe('312 MB');
    expect(formatBytes(1.5 * 1024 ** 3)).toBe('1.5 GB');
  });

  test('the usage line', () => {
    expect(storageLine({ sessions: 12, bytes: 3 * 1024 ** 3 })).toBe('12 sessions · 3.0 GB');
    expect(storageLine({ sessions: 1, bytes: 5 * 1024 ** 2 })).toBe('1 session · 5 MB');
  });
});

describe('holds', () => {
  test('describe when held, or that the schedule applies', () => {
    expect(holdDescription({ id: 'a', title: 'A', heldAt: JULY_28 })).toBe('Held since 28 July');
    expect(holdDescription({ id: 'b', title: 'B', heldAt: null })).toBe('Follows the schedule');
  });

  test('candidates leave out what is listed and come newest first', () => {
    const session = (id: string, startedAt: string) => ({ id, title: id, startedAt, languages: [] });
    const sessions = [
      session('old', '2026-06-01T10:00:00Z'),
      session('listed', '2026-07-01T10:00:00Z'),
      session('new', '2026-08-01T10:00:00Z'),
    ];
    const listed = [{ id: 'listed', title: 'listed', heldAt: null }];
    expect(holdCandidates(sessions, listed).map((s) => s.id)).toEqual(['new', 'old']);
    expect(sessions.map((s) => s.id)).toEqual(['old', 'listed', 'new']);
  });
});
