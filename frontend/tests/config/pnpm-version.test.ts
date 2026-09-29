import { describe, expect, test } from 'bun:test';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

// pnpm/action-setup fails when its `version` disagrees with "packageManager" in package.json,
// and the docs quote a version too. Keep all of them on the one that package.json pins.
const repoRoot = join(import.meta.dir, '..', '..', '..');
const pinned = JSON.parse(readFileSync(join(repoRoot, 'frontend/package.json'), 'utf8')).packageManager as string;
const pinnedVersion = pinned.replace(/^pnpm@/, '');

describe('pnpm version', () => {
  test('package.json pins a pnpm version', () => {
    expect(pinned).toMatch(/^pnpm@\d+\.\d+\.\d+$/);
  });

  const workflowsDir = join(repoRoot, '.github/workflows');
  for (const name of readdirSync(workflowsDir).filter(file => file.endsWith('.yml'))) {
    const text = readFileSync(join(workflowsDir, name), 'utf8');
    const versions = [...text.matchAll(/pnpm\/action-setup@v\d+\s*\n\s*with:\s*\n\s*version:\s*['"]?([\d.]+)['"]?/g)].map(match => match[1]);
    if (versions.length === 0) continue;
    test(`${name} installs the pinned pnpm`, () => {
      for (const version of versions) expect(version).toBe(pinnedVersion);
    });
  }

  test('the build docs tell people to install the pinned pnpm', () => {
    const docs = readFileSync(join(repoRoot, 'docs/BUILDING.md'), 'utf8');
    const quoted = [...docs.matchAll(/pnpm@(\d+\.\d+\.\d+)/g)].map(match => match[1]);
    expect(quoted.length).toBeGreaterThan(0);
    for (const version of quoted) expect(version).toBe(pinnedVersion);
  });
});
