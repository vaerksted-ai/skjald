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
  test('the app and the Live Activity extension carry the tauri.conf.json version', () => {
    const shorts = [...projectYml.matchAll(/CFBundleShortVersionString:\s*"?([\d.]+)"?/g)].map((m) => m[1]);
    expect(shorts.length).toBe(2);
    for (const version of shorts) expect(version).toBe(appVersion);
  });

  // App Store Connect wants CFBundleVersion to rise on every upload, and ITMS-90473 wants the
  // extension's to equal the app's. It is an integer build number, separate from the version.
  test('the app and the extension share one integer build number', () => {
    const builds = [...projectYml.matchAll(/CFBundleVersion:\s*"?([^"\s]+)"?/g)].map((m) => m[1]);
    expect(builds.length).toBe(2);
    expect(builds[0]).toBe(builds[1]);
    expect(builds[0]).toMatch(/^\d+$/);
  });

  test('the deployment target agrees across project.yml, tauri.ios.conf.json and CI', () => {
    const target = projectYml.match(/deploymentTarget:\s*\n(?:\s*#.*\n)*\s*iOS:\s*([\d.]+)/)?.[1];
    expect(target).toBe('16.4');
    const tauriIos = JSON.parse(read('frontend/src-tauri/tauri.ios.conf.json'));
    expect(tauriIos.bundle.iOS.minimumSystemVersion).toBe(target);
    expect(read('.github/workflows/ci.yml')).toContain(`IPHONEOS_DEPLOYMENT_TARGET=${target}`);
  });
});
