import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { AUDIO_EXTENSIONS, TRANSCRIPT_EXTENSIONS, isImportableExtension, isTranscriptFormat } from '../../src/constants/audioFormats';
import { importDateForCore, todayLocalISO } from '../../src/lib/importDate';

// The lists live in skjald-core; src-tauri/src/audio only re-exports them.
const rustList = (file: string, name: string): string[] => {
  const src = readFileSync(join(__dirname, '../../../skjald-core/src', file), 'utf8');
  const body = src.match(new RegExp(`${name}: &\\[&str\\] = &\\[([^\\]]*)\\]`))?.[1] ?? '';
  return [...body.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
};

describe('import formats', () => {
  test('audio extensions match the Rust list', () => {
    expect([...AUDIO_EXTENSIONS].map(String).sort()).toEqual(rustList('audio_files.rs', 'AUDIO_EXTENSIONS').sort());
  });

  test('transcript extensions match the Rust list', () => {
    expect([...TRANSCRIPT_EXTENSIONS].map(String).sort()).toEqual(rustList('importing/transcript.rs', 'TRANSCRIPT_EXTENSIONS').sort());
  });

  test('importable covers audio and transcripts, case-insensitively', () => {
    expect(isImportableExtension('M4A')).toBe(true);
    expect(isImportableExtension('VTT')).toBe(true);
    expect(isImportableExtension('pdf')).toBe(false);
    expect(isTranscriptFormat('SRT')).toBe(true);
    expect(isTranscriptFormat('M4A')).toBe(false);
    expect(isTranscriptFormat(undefined)).toBe(false);
  });
});

describe('import date', () => {
  test('today sends null (real time), another day sends the day', () => {
    const today = todayLocalISO(new Date(2026, 8, 30, 23, 59));
    expect(today).toBe('2026-09-30');
    expect(importDateForCore('2026-09-30', today)).toBeNull();
    expect(importDateForCore('2026-03-14', today)).toBe('2026-03-14');
    expect(importDateForCore('', today)).toBeNull();
  });
});
