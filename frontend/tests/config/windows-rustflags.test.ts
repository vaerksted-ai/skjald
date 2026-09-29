import { describe, expect, test } from 'bun:test';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

// Cargo treats the RUSTFLAGS environment variable as a replacement for the rustflags in
// .cargo/config.toml, not an addition. A workflow that sets RUSTFLAGS therefore silently
// drops every flag the config relies on (here: crt-static, which the prebuilt sherpa-onnx
// libraries need to avoid LNK2038/LNK1169 on Windows).
const repoRoot = join(import.meta.dir, '..', '..', '..');
const cargoConfig = readFileSync(join(repoRoot, 'frontend/src-tauri/.cargo/config.toml'), 'utf8');
const workflowsDir = join(repoRoot, '.github/workflows');

function windowsTargetFeatures(): string[] {
  const section = cargoConfig.match(/\[target\.x86_64-pc-windows-msvc\]\s*rustflags\s*=\s*\[([^\]]*)\]/);
  if (!section) return [];
  return [...section[1].matchAll(/target-feature=([^"]+)"/g)].map(match => `target-feature=${match[1]}`);
}

describe('Windows RUSTFLAGS in CI', () => {
  const required = windowsTargetFeatures();

  test('the cargo config still declares the Windows target features this test guards', () => {
    expect(required).toContain('target-feature=+crt-static');
  });

  const workflows = readdirSync(workflowsDir)
    .filter(name => name.endsWith('.yml'))
    .map(name => ({ name, text: readFileSync(join(workflowsDir, name), 'utf8') }))
    .filter(({ text }) => /RUSTFLAGS=/.test(text));

  test('at least one workflow sets RUSTFLAGS (otherwise this guard is stale)', () => {
    expect(workflows.length).toBeGreaterThan(0);
  });

  for (const { name, text } of workflows) {
    test(`${name} keeps the config's Windows target features in RUSTFLAGS`, () => {
      const assignments = [...text.matchAll(/"RUSTFLAGS=([^"]*)"/g)].map(match => match[1]);
      expect(assignments.length).toBeGreaterThan(0);
      for (const value of assignments) {
        for (const feature of required) {
          expect(value).toContain(feature);
        }
      }
    });
  }
});
