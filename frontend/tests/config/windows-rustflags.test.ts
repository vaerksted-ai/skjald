import { describe, expect, test } from 'bun:test';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

// Cargo treats the RUSTFLAGS environment variable as a replacement for the rustflags in
// .cargo/config.toml, not an addition, and a workflow exports it to every later cargo call.
// That pulls in two opposite directions on Windows:
//   - the app needs crt-static (sherpa-onnx's prebuilt libraries are /MT; without it the link
//     fails with LNK2038/LNK1169), but the config only supplies it when RUSTFLAGS is unset;
//   - the llama-helper sidecar must NOT get it: llama.cpp is built by CMake as /MD, so a static
//     Rust CRT fails to link it (LNK2038 in libllama_cpp_sys_2).
// So the workflows export RUSTFLAGS without the config's target features for the sidecar, keep
// the full set in APP_RUSTFLAGS, and switch RUSTFLAGS to it only right before the app build.
const repoRoot = join(import.meta.dir, '..', '..', '..');
const cargoConfig = readFileSync(join(repoRoot, 'frontend/src-tauri/.cargo/config.toml'), 'utf8');
const workflowsDir = join(repoRoot, '.github/workflows');

function windowsTargetFeatures(): string[] {
  const section = cargoConfig.match(/\[target\.x86_64-pc-windows-msvc\]\s*rustflags\s*=\s*\[([^\]]*)\]/);
  if (!section) return [];
  return [...section[1].matchAll(/target-feature=([^"]+)"/g)].map(match => `target-feature=${match[1]}`);
}

const assignments = (text: string, name: string) =>
  [...text.matchAll(new RegExp(`"${name}=([^"]*)"`, 'g'))].map(match => match[1]);

describe('Windows RUSTFLAGS in CI', () => {
  const required = windowsTargetFeatures();

  test('the cargo config still declares the Windows target features this test guards', () => {
    expect(required).toContain('target-feature=+crt-static');
  });

  const workflows = readdirSync(workflowsDir)
    .filter(name => name.endsWith('.yml'))
    .map(name => ({ name, text: readFileSync(join(workflowsDir, name), 'utf8') }))
    .filter(({ text }) => /"RUSTFLAGS=/.test(text));

  test('at least one workflow sets RUSTFLAGS (otherwise this guard is stale)', () => {
    expect(workflows.length).toBeGreaterThan(0);
  });

  for (const { name, text } of workflows) {
    describe(name, () => {
      test('the global RUSTFLAGS leaves out the static CRT, which the llama-helper sidecar cannot take', () => {
        const global = assignments(text, 'RUSTFLAGS').filter(value => !value.includes('$env:'));
        expect(global.length).toBeGreaterThan(0);
        for (const value of global) {
          for (const feature of required) expect(value).not.toContain(feature);
        }
      });

      test("APP_RUSTFLAGS carries every target feature the cargo config requires", () => {
        const app = assignments(text, 'APP_RUSTFLAGS');
        expect(app.length).toBeGreaterThan(0);
        for (const value of app) {
          for (const feature of required) expect(value).toContain(feature);
        }
      });

      test('RUSTFLAGS switches to APP_RUSTFLAGS after the last sidecar build and before the first app build', () => {
        const switchAt = text.indexOf('"RUSTFLAGS=$env:APP_RUSTFLAGS"');
        const lastSidecar = text.lastIndexOf('cargo build --release -p llama-helper');
        const firstApp = text.indexOf('tauri-apps/tauri-action');
        expect(switchAt).toBeGreaterThan(-1);
        expect(lastSidecar).toBeGreaterThan(-1);
        expect(firstApp).toBeGreaterThan(-1);
        expect(lastSidecar).toBeLessThan(switchAt);
        expect(switchAt).toBeLessThan(firstApp);
      });
    });
  }
});
