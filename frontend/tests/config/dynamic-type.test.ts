import { describe, expect, test } from 'bun:test';
import { mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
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
    expect(dynamicTypeScale(53)).toBeCloseTo(53 / 17); // AX5, the largest iOS size, is not clamped
    expect(dynamicTypeScale(200)).toBe(DYNAMIC_TYPE_MAX_SCALE);
    expect(DYNAMIC_TYPE_MAX_SCALE).toBeGreaterThanOrEqual(53 / 17);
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
    // Robustness: a bad reading keeps the last scale, and it re-reads when the page may have changed.
    expect(DYNAMIC_TYPE_BOOT_SCRIPT).toContain('isFinite(px)');
    for (const ev of ['visibilitychange', 'focus', 'pageshow', 'resize']) expect(DYNAMIC_TYPE_BOOT_SCRIPT).toContain(`'${ev}'`);
    expect(DYNAMIC_TYPE_BOOT_SCRIPT).toContain('visualViewport');
    expect(() => new Function(DYNAMIC_TYPE_BOOT_SCRIPT)).not.toThrow();
    expect(layout).toContain('DYNAMIC_TYPE_BOOT_SCRIPT');
  });

  test('named font sizes are rem', () => {
    const block = tailwind.slice(tailwind.indexOf('fontSize: {'), tailwind.indexOf('boxShadow'));
    expect(block).not.toMatch(/\d+(\.\d+)?px/);
  });

  test('classes the boot script adds are safelisted (Tailwind purges unseen classes in @layer)', () => {
    expect(tailwind).toContain("'dynamic-type'");
    expect(tailwind).toContain("'dt-large'");
  });

  test('spacing is px so only text scales', () => {
    expect(tailwind).toContain('spacing: pxSpacing');
  });

  // A px font size silently opts a piece of text out of Dynamic Type. Allowed: rem, em, and a px
  // CAP inside min() (`text-[length:min(0.8125rem,13px)]`), which is the deliberate opt-out for chrome.
  const PX_FONT_PATTERNS: [RegExp, string][] = [
    [/text-\[(?:length:)?[0-9.]+px\]/, 'text-[12px] class'],
    [/fontSize\s*:\s*[0-9.]+\s*[,}\n]/, 'inline style fontSize: <number>'],
    [/fontSize\s*:\s*['"`][0-9.]+px/, "inline style fontSize: '12px'"],
    [/fontSize=\{?\s*[0-9]/, 'fontSize attribute'],
    [/font-size:\s*[0-9.]+px/, 'font-size: 12px in css'],
    [/\bfont:\s*[^;]*[0-9.]+px\//, 'font: shorthand with px size'],
  ];

  function pxFontOffenders(files: string[]): string[] {
    const out: string[] = [];
    for (const f of files) {
      if (f.endsWith('lib/dynamicType.ts')) continue;
      const lines = readFileSync(f, 'utf8').split('\n');
      lines.forEach((line, i) => {
        for (const [re, what] of PX_FONT_PATTERNS) if (re.test(line)) out.push(`${f.replace(root, '')}:${i + 1} ${what}`);
      });
    }
    return out;
  }

  function walkCss(dir: string, out: string[] = []): string[] {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walkCss(p, out);
      else if (name.endsWith('.css')) out.push(p);
    }
    return out;
  }

  test('no component or stylesheet sets a font size in px', () => {
    const files = [...walk(join(root, 'src')), ...walkCss(join(root, 'src'))];
    expect(pxFontOffenders(files)).toEqual([]);
  });

  test('the px font guard catches what it should', () => {
    const dir = join(tmpdir(), `dt-guard-${process.pid}`);
    mkdirSync(dir, { recursive: true });
    const bad = join(dir, 'bad.tsx');
    const good = join(dir, 'good.tsx');
    writeFileSync(bad, ['<a className="text-[13px]" />', '<b style={{ fontSize: 14 }} />', "<b style={{ fontSize: '14px' }} />", 'a { font-size: 12px; }'].join('\n'));
    writeFileSync(good, ['<a className="text-[0.8125rem]" />', '<a className="text-[length:min(0.8125rem,13px)]" />', "<b style={{ fontSize: '1em' }} />", 'a { font-size: calc(16px * var(--s)); }'].join('\n'));
    expect(pxFontOffenders([bad]).length).toBe(4);
    expect(pxFontOffenders([good])).toEqual([]);
    rmSync(dir, { recursive: true, force: true });
  });
});
