import { describe, expect, test } from 'bun:test';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';

// The v4 palette is bronze on warm grey (tokens in globals.css, names in tailwind.config.js).
// The pre-v4 Tailwind palette (gray-100, blue-600, red-500 ...) and hard white/black brought
// the old blue-and-grey look back one component at a time, so this fails on any of them in
// shipped source. Use the tokens instead: paper, surface, ink, ink-secondary/-muted, hairline,
// accent (bronze), signal (recording, failure, destructive), lift (white glass fills),
// bg-scrim (the dimmer behind a dialog) and `.glass`.
const srcRoot = join(import.meta.dir, '..', '..', 'src');

const NAMED = 'gray|grey|blue|red|green|slate|zinc|neutral|stone|amber|yellow|orange|indigo|purple|pink|emerald|sky|teal|cyan|lime|rose|violet|fuchsia';
const UTILITIES = 'bg|text|border|ring|from|to|via|fill|stroke|divide|outline|placeholder|shadow|accent|caret|decoration';

// A named-palette class with a shade: bg-gray-100, text-blue-600/50, dark:border-red-800 ...
const PALETTE = new RegExp(`(?<![\\w-])(?:${UTILITIES})-(?:${NAMED})-\\d{2,3}(?![\\w])`);
// Hard white / black used as a design colour, opacity variants included (bg-white/60, bg-black/50).
const HARD = /(?<![\w-])(?:bg|text|border|ring|fill|stroke|outline|divide|from|to|via|shadow)-(?:white|black)(?![\w-])/;
// A dark: variant that reaches for the palette above or for white/black.
const DARK = new RegExp(`dark:[^\\s'"\`]*-(?:${NAMED}|white|black)(?![\\w])`);

// path (relative to frontend/src) -> why hard white/black or a named palette colour is right
// there. Empty on purpose: a video overlay or a third-party embed would go here with its reason.
const allowed: Record<string, string> = {};

function walk(directory: string): string[] {
  return readdirSync(directory).flatMap(name => {
    const path = join(directory, name);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}

const files = walk(srcRoot).filter(path => /\.tsx?$/.test(path));

function offenders(pattern: RegExp): string[] {
  return files
    .map(path => ({ path: relative(srcRoot, path), lines: readFileSync(path, 'utf8').split('\n') }))
    .filter(({ path }) => !(path in allowed))
    .flatMap(({ path, lines }) =>
      lines.flatMap((line, index) => {
        const match = line.match(pattern);
        return match ? [`${path}:${index + 1}: ${match[0]}`] : [];
      }),
    );
}

describe('legacy palette', () => {
  test('the scan actually covers the source', () => {
    expect(files.length).toBeGreaterThan(100);
  });

  test('no pre-v4 Tailwind palette classes (bg-gray-100, text-blue-600, border-red-200 ...)', () => {
    expect(offenders(PALETTE)).toEqual([]);
  });

  test('no bg-white, bg-black, text-white or text-black as a design colour', () => {
    expect(offenders(HARD)).toEqual([]);
  });

  test('no dark: variant that references the removed palette', () => {
    expect(offenders(DARK)).toEqual([]);
  });

  test('every allow-list entry still exists and still needs its exemption', () => {
    const stale = Object.keys(allowed).filter(path => {
      const text = readFileSync(join(srcRoot, path), 'utf8');
      return !text.split('\n').some(line => PALETTE.test(line) || HARD.test(line) || DARK.test(line));
    });
    expect(stale).toEqual([]);
  });
});
