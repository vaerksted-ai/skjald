import { describe, expect, test } from 'bun:test';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import {
  DYNAMIC_TYPE_BOOT_SCRIPT,
  DYNAMIC_TYPE_MAX_SCALE,
  DYNAMIC_TYPE_MIN_SCALE,
  dynamicTypeScale,
} from '../../src/lib/dynamicType';

// Dynamic Type works because every font size is rem and the root font-size follows iOS's text
// size. A px font size would silently opt out, so this pins both halves.
const root = join(import.meta.dir, '..', '..');
const css = readFileSync(join(root, 'src/app/globals.css'), 'utf8');
const tailwind = readFileSync(join(root, 'tailwind.config.js'), 'utf8');
const layout = readFileSync(join(root, 'src/app/layout.tsx'), 'utf8');

function walk(dir: string, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) walk(p, out);
    else if (/\.(tsx|ts)$/.test(name)) out.push(p);
  }
  return out;
}

describe('dynamic type', () => {
  test('scale is 1 at the default body size and clamped', () => {
    expect(dynamicTypeScale(17)).toBe(1);
    expect(dynamicTypeScale(23)).toBeCloseTo(23 / 17);
    expect(dynamicTypeScale(53)).toBe(DYNAMIC_TYPE_MAX_SCALE);
    expect(dynamicTypeScale(10)).toBe(DYNAMIC_TYPE_MIN_SCALE);
    expect(dynamicTypeScale(NaN)).toBe(1);
  });

  test('root size is driven by --dt-scale, only under .dynamic-type', () => {
    expect(css).toMatch(/html\.dynamic-type\s*\{\s*font-size:\s*calc\(16px \* var\(--dt-scale, 1\)\);/);
  });

  test('boot script is iOS-only, reads the body size and is mounted', () => {
    expect(DYNAMIC_TYPE_BOOT_SCRIPT).toContain('iPhone|iPad|iPod');
    expect(DYNAMIC_TYPE_BOOT_SCRIPT).toContain('-apple-system-body');
    expect(DYNAMIC_TYPE_BOOT_SCRIPT).toContain('--dt-scale');
    expect(layout).toContain('DYNAMIC_TYPE_BOOT_SCRIPT');
  });

  test('named font sizes are rem', () => {
    const block = tailwind.slice(tailwind.indexOf('fontSize: {'), tailwind.indexOf('boxShadow'));
    expect(block).not.toMatch(/\d+(\.\d+)?px/);
  });

  test('no component sets a font size in px', () => {
    const offenders: string[] = [];
    for (const f of walk(join(root, 'src'))) {
      const src = readFileSync(f, 'utf8');
      if (/text-\[[0-9.]+px\]/.test(src)) offenders.push(f);
    }
    expect(offenders).toEqual([]);
  });
});
