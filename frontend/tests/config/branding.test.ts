import { describe, expect, test } from 'bun:test';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';

// Skjald is a fork of Meetily. Upstream text arrives with every sync (and an auto-merge can
// bring it in without a conflict), so a user-facing "Meetily" can slip in unnoticed. This
// fails on any mention in shipped source that is not one of the deliberate ones below.
const repoRoot = join(import.meta.dir, '..', '..', '..');
const scanned = ['frontend/src', 'frontend/src-tauri/src', 'frontend/public'];
const extensions = new Set(['.ts', '.tsx', '.rs', '.css', '.json', '.html', '.txt']);
const mention = /meetily|zackriya|meeting-minutes/i;

// path -> why the mention is legitimate
const allowed: Record<string, string> = {
  'frontend/src/components/DatabaseImport/HomebrewDatabaseDetector.tsx': 'detects a previous Meetily install to import from',
  'frontend/src/components/DatabaseImport/LegacyDatabaseImport.tsx': 'imports data from a previous Meetily install',
  'frontend/src/contexts/OnboardingContext.tsx': 'legacy Meetily database path for import detection',
  'frontend/src-tauri/src/parakeet_engine/parakeet_engine.rs': 'third-party host of the Parakeet model files',
  'frontend/src-tauri/src/audio/pipeline.rs': 'comment naming the upstream project whose live-VAD policy this follows',
};

function walk(directory: string): string[] {
  return readdirSync(directory).flatMap(name => {
    const path = join(directory, name);
    if (name === 'node_modules' || name === 'target') return [];
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}

describe('branding', () => {
  const files = scanned
    .flatMap(directory => walk(join(repoRoot, directory)))
    .filter(path => extensions.has(path.slice(path.lastIndexOf('.'))));

  test('the scan actually covers the shipped source', () => {
    expect(files.length).toBeGreaterThan(100);
  });

  test('no unexpected Meetily/Zackriya mentions in shipped source', () => {
    const offenders = files
      .map(path => ({ path: relative(repoRoot, path), text: readFileSync(path, 'utf8') }))
      .filter(({ path, text }) => mention.test(text) && !(path in allowed))
      .map(({ path, text }) => `${path}: ${text.split('\n').find(line => mention.test(line))?.trim().slice(0, 100)}`);
    expect(offenders).toEqual([]);
  });

  test("the crate's authors are Skjald's, not upstream's", () => {
    const cargo = readFileSync(join(repoRoot, 'frontend/src-tauri/Cargo.toml'), 'utf8');
    const authors = cargo.match(/^authors\s*=\s*\[(.*)\]/m)?.[1] ?? '';
    expect(authors).toContain('Vaerksted AI');
    expect(authors).not.toContain('Sujith');
  });

  test('every allowlist entry still needs its exemption', () => {
    const stale = Object.keys(allowed).filter(path => !mention.test(readFileSync(join(repoRoot, path), 'utf8')));
    expect(stale).toEqual([]);
  });
});
