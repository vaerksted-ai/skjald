import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

// gen/apple/project.yml is hand-maintained (see CLAUDE.md), so nothing bumps its versions or
// deployment target when tauri.conf.json changes. The App Store rejects an app whose embedded
// Live Activity extension has a different version (ITMS-90473), and the on-device outcome
// model's framework needs iOS 16.4.
const repoRoot = join(import.meta.dir, '..', '..', '..');
const read = (path: string) => readFileSync(join(repoRoot, path), 'utf8');
const appVersion = JSON.parse(read('frontend/src-tauri/tauri.conf.json')).version as string;
const projectYml = read('frontend/src-tauri/gen/apple/project.yml');

describe('iOS project versions', () => {
  test('the app, the Live Activity extension, the watch app and its complication carry the tauri.conf.json version', () => {
    const versions = [...projectYml.matchAll(/CFBundle(?:ShortVersionString|Version):\s*"?([\d.]+)"?/g)].map((m) => m[1]);
    expect(versions.length).toBe(8); // four targets, two keys each
    for (const version of versions) expect(version).toBe(appVersion);
  });

  test('the deployment target agrees across project.yml, tauri.ios.conf.json and CI', () => {
    const target = projectYml.match(/deploymentTarget:\s*\n(?:\s*#.*\n)*\s*iOS:\s*([\d.]+)/)?.[1];
    expect(target).toBe('16.4');
    const tauriIos = JSON.parse(read('frontend/src-tauri/tauri.ios.conf.json'));
    expect(tauriIos.bundle.iOS.minimumSystemVersion).toBe(target);
    expect(read('.github/workflows/ci.yml')).toContain(`IPHONEOS_DEPLOYMENT_TARGET=${target}`);
  });
});
