import { describe, expect, test } from 'bun:test';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

// The v4 handoff (design_handoff_skjald_v4/README.md, "Colour") fixes the palette to bronze on
// warm grey and says it "must not drift back towards cream (#FAFAF8 / #F0EDE7) - that was
// explicitly rejected". These tests pin the README's values and fail if the v2 palette returns.
const root = join(import.meta.dir, '..', '..');
const css = readFileSync(join(root, 'src/app/globals.css'), 'utf8');
const tailwind = readFileSync(join(root, 'tailwind.config.js'), 'utf8');

// token -> [R G B channels, README hex]
const channels: Record<string, [string, string]> = {
  paper: ['245 244 241', '#F5F4F1'],
  surface: ['235 233 228', '#EBE9E4'],
  'surface-2': ['239 237 233', '#EFEDE9'],
  ink: ['32 31 27', '#201F1B'],
  'ink-hover': ['51 49 44', '#33312C'],
  'ink-deep': ['40 38 34', '#282622'],
  'ink-secondary': ['85 82 75', '#55524B'],
  'ink-muted': ['105 101 93', '#69655D'],
  'ink-disabled': ['158 154 145', '#9E9A91'],
  'ink-faint': ['145 141 132', '#918D84'],
  hairline: ['218 215 208', '#DAD7D0'],
  'line-strong': ['203 199 191', '#CBC7BF'],
  'line-stronger': ['187 183 174', '#BBB7AE'],
  'accent-rgb': ['122 82 48', '#7A5230'],
  'accent-hover': ['95 63 36', '#5F3F24'],
  signal: ['214 69 43', '#D6452B'],
};

function hex(channelsString: string): string {
  return '#' + channelsString.split(' ').map(n => Number(n).toString(16).padStart(2, '0')).join('').toUpperCase();
}

describe('design tokens', () => {
  for (const [token, [rgb, expected]] of Object.entries(channels)) {
    test(`--${token} is ${expected}`, () => {
      expect(hex(rgb)).toBe(expected);
      expect(css).toMatch(new RegExp(`--${token}:\\s*${rgb};`));
    });
  }

  test('the shadcn accent is the bronze, not the v2 blue', () => {
    expect(css).toMatch(/--accent:\s*27\.6 43\.5% 33\.3%;/);
    expect(css).not.toMatch(/221 83% 53%/);
  });

  test('the Liquid Glass recipe matches the README', () => {
    expect(css).toContain('--glass: rgba(255, 255, 255, 0.58);');
    expect(css).toContain('blur(22px) saturate(190%)');
    expect(css).toContain('--glass-border: rgba(255, 255, 255, 0.75);');
    expect(css).toContain('0 10px 28px rgba(32, 31, 27, 0.14)');
    expect(css).toContain('inset 0 1px 0 rgba(255, 255, 255, 0.95)');
    expect(css).toContain('inset 0 -1px 0 rgba(32, 31, 27, 0.06)');
  });

  test('glass has a Reduce Transparency / Increase Contrast fallback', () => {
    expect(css).toContain('prefers-reduced-transparency: reduce');
    expect(css).toContain('prefers-contrast: more');
    expect(css).toContain('data-reduce-transparency');
  });

  test('the serif is Source Serif 4', () => {
    expect(css).toContain("--font-source-serif: 'Source Serif 4'");
    expect(tailwind).toContain('var(--font-source-serif)');
    expect(css + tailwind).not.toMatch(/newsreader/i);
  });

  test('radii and motion follow the README', () => {
    for (const fragment of ["dialog: '22px'", "sheet: '24px'", "'fade .25s ease'", "'rise .25s ease'", "'slidein .22s ease'", "'spinner .8s linear infinite'", "'blip 1.6s ease-in-out infinite'"]) {
      expect(tailwind).toContain(fragment);
    }
  });
});

describe('dark tokens (Handoff v4, section 2)', () => {
  const dark = css.slice(css.indexOf('.dark {'));
  const values: Record<string, string> = {
    paper: '#201F1B',
    surface: '#282622',
    ink: '#F5F4F1',
    'ink-secondary': '#BBB7AE',
    'ink-muted': '#9E9A91',
    hairline: '#33312C',
    'accent-rgb': '#C9A27E',
  };
  for (const [token, expected] of Object.entries(values)) {
    test(`.dark --${token} is ${expected}`, () => {
      const match = dark.match(new RegExp(`--${token}:\\s*(\\d+ \\d+ \\d+);`));
      expect(match).not.toBeNull();
      expect(hex(match![1])).toBe(expected);
    });
  }

  test('the record dot is not redefined for dark', () => {
    expect(dark).not.toMatch(/--signal:/);
  });
});

describe('the v2 palette is gone', () => {
  const old = /#FAFAF8|#F0EDE7|#111110|#B5311A|250 250 248|240 237 231|17 17 16|181 49 26|rgba\(17, ?17, ?16/i;

  function walk(directory: string): string[] {
    return readdirSync(directory).flatMap(name => {
      const path = join(directory, name);
      return statSync(path).isDirectory() ? walk(path) : [path];
    });
  }

  test('no source file uses a cream or v2 ink value', () => {
    const offenders = walk(join(root, 'src'))
      .filter(path => /\.(tsx?|css)$/.test(path))
      .filter(path => {
        // globals.css is allowed to *name* the rejected hexes in the warning comment.
        const text = readFileSync(path, 'utf8');
        return old.test(path.endsWith('globals.css') ? text.replace(/\/\*[\s\S]*?\*\//g, '') : text);
      });
    expect(offenders).toEqual([]);
  });
});
