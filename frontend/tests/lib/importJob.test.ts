import { describe, expect, test } from 'bun:test';
import {
  importDoneLine,
  importPercent,
  importStageLabel,
  isWatchSource,
  stripExtension,
} from '../../src/lib/importJob';

describe('importJob', () => {
  test('stage labels', () => {
    expect(importStageLabel('vad')).toBe('Transcribing on device');
    expect(importStageLabel('weird')).toBe('weird');
    expect(importStageLabel(null)).toBe('Reading the file where it sits.');
  });
  test('percent clamps', () => {
    expect(importPercent(140)).toBe(100);
    expect(importPercent(-3)).toBe(0);
    expect(importPercent(NaN)).toBe(0);
    expect(importPercent(41.6)).toBe(42);
  });
  test('done line', () => {
    expect(importDoneLine('Kickoff', true)).toBe('Kickoff is written up.');
    expect(importDoneLine('Kickoff', false)).toBe('Kickoff is imported.');
  });
  test('extension and watch', () => {
    expect(stripExtension('a.b.m4a')).toBe('a.b');
    expect(isWatchSource('Watch')).toBe(true);
    expect(isWatchSource(null)).toBe(false);
    expect(isWatchSource('import')).toBe(false);
  });
});
