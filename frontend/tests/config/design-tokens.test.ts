import { describe, expect, test } from 'bun:test';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

// The v5 "Night edition" handoff (design_handoff_skjald_v5/README.md, section 2) fixes two
// themes. Dark is the default and lives on :root; `:root.light` overrides it. These tests
// pin the README's hex values and fail if the v2 cream or the v4 bronze palette returns.
const root = join(import.meta.dir, '..', '..');
const css = readFileSync(join(root, 'src/app/globals.css'), 'utf8');
const tailwind = readFileSync(join(root, 'tailwind.config.js'), 'utf8');

const darkBlock = css.slice(css.indexOf(':root {'), css.indexOf(':root.light {'));
const lightBlock = css.slice(css.indexOf(':root.light {'), css.indexOf('/* Liquid Glass: every'));

function hex(channels: string): string {
  return '#' + channels.split(' ').map(n => Number(n).toString(16).padStart(2, '0')).join('').toUpperCase();
}

function channel(block: string, token: string): string {
  const match = block.match(new RegExp(`--${token}:\\s*(\\d+ \\d+ \\d+);`));
  expect(match).not.toBeNull();
  return hex(match![1]);
}

// token -> README hex
const dark: Record<string, string> = {
  page: '#0E0D1C',
  bg: '#151328',
  fg: '#F3EEF6',
  lede: '#D9D3E6',
  muted: '#A9A3BC',
  dim: '#9189B0',
  dimmer: '#4A4466',
  pink: '#FF4FA3',
  cyan: '#5CE6FF',
};

const light: Record<string, string> = {
  page: '#ECE9F3',
  bg: '#F7F5FB',
  fg: '#1B1730',
  lede: '#2C2745',
  muted: '#5E5878',
  dim: '#6A6484',
  dimmer: '#B9B4CC',
  pink: '#BE2873',
  cyan: '#097390',
};

// The v4 names stay as aliases onto the v5 palette. They must not drift from it.
const aliases: Array<[string, string]> = [
  ['paper', 'bg'],
  ['ink', 'fg'],
  ['ink-secondary', 'lede'],
  ['ink-muted', 'muted'],
  ['ink-disabled', 'dim'],
  ['accent-rgb', 'cyan'],
  ['signal', 'pink'],
];

describe('dark tokens (default)', () => {
  for (const [token, expected] of Object.entries(dark)) {
    test(`--${token} is ${expected}`, () => {
      expect(channel(darkBlock, token)).toBe(expected);
    });
  }
  for (const [alias, target] of aliases) {
    test(`--${alias} follows --${target}`, () => {
      expect(channel(darkBlock, alias)).toBe(dark[target]);
    });
  }

  test('translucent tokens match the README', () => {
    for (const fragment of [
      '--rule: rgba(243, 238, 246, 0.1);',
      '--border-a: rgba(243, 238, 246, 0.2);',
      '--glass: rgba(243, 238, 246, 0.08);',
      '--seg-on: rgba(243, 238, 246, 0.16);',
      '--track: rgba(243, 238, 246, 0.12);',
      '--sheet: rgba(30, 27, 52, 0.8);',
      '--scrim: rgba(14, 13, 28, 0.5);',
      '--sheen: rgba(255, 255, 255, 0.18);',
      '--hover: rgba(255, 255, 255, 0.08);',
    ]) {
      expect(darkBlock).toContain(fragment);
    }
  });
});

describe('light tokens', () => {
  for (const [token, expected] of Object.entries(light)) {
    test(`:root.light --${token} is ${expected}`, () => {
      expect(channel(lightBlock, token)).toBe(expected);
    });
  }
  for (const [alias, target] of aliases) {
    test(`:root.light --${alias} follows --${target}`, () => {
      expect(channel(lightBlock, alias)).toBe(light[target]);
    });
  }

  test('translucent tokens match the README', () => {
    for (const fragment of [
      '--rule: rgba(27, 23, 48, 0.1);',
      '--border-a: rgba(27, 23, 48, 0.14);',
      '--glass: rgba(255, 255, 255, 0.6);',
      '--seg-on: rgba(255, 255, 255, 0.95);',
      '--track: rgba(27, 23, 48, 0.1);',
      '--sheet: rgba(247, 245, 251, 0.82);',
      '--scrim: rgba(27, 23, 48, 0.25);',
      '--sheen: rgba(255, 255, 255, 0.95);',
      '--hover: rgba(27, 23, 48, 0.06);',
    ]) {
      expect(lightBlock).toContain(fragment);
    }
  });

  test('the theme is applied by class, and the window is not forced Light', () => {
    expect(tailwind).toContain("darkMode: ['class']");
    for (const file of ['tauri.conf.json', 'tauri.macos.conf.json']) {
      expect(readFileSync(join(root, 'src-tauri', file), 'utf8')).not.toMatch(/"theme":\s*"Light"/);
    }
  });
});

describe('shared', () => {
  test('sunset gradients match the README', () => {
    expect(css).toContain('linear-gradient(135deg, #ff8a5b 0%, rgb(var(--pink)) 60%, #7a4bff 100%)');
    expect(css).toContain('linear-gradient(160deg, #b8336e 0%, #7a2e8f 55%, #3d2a8f 100%)');
  });

  test('the shadcn accent is cyan and destructive is pink', () => {
    expect(darkBlock).toMatch(/--accent:\s*189\.2 100% 68%;/);
    expect(darkBlock).toMatch(/--destructive:\s*331\.4 100% 65\.5%;/);
    expect(lightBlock).toMatch(/--accent:\s*192\.9 88\.2% 30%;/);
    expect(lightBlock).toMatch(/--destructive:\s*330 65\.2% 45\.1%;/);
  });

  test('the pink fill behind white text clears 4.5:1 in both themes', () => {
    const luminance = (channels: string) => {
      const [r, g, b] = channels.split(' ').map(n => {
        const c = Number(n) / 255;
        return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    for (const block of [darkBlock, lightBlock]) {
      const match = block.match(/--pink-solid:\s*(\d+ \d+ \d+);/);
      expect(match).not.toBeNull();
      expect(1.05 / (luminance(match![1]) + 0.05)).toBeGreaterThanOrEqual(4.5);
    }
    expect(tailwind).toContain("'pink-solid': 'rgb(var(--pink-solid) / <alpha-value>)'");
  });

  test('the glass recipe matches the README', () => {
    expect(darkBlock).toContain('--glass-blur: blur(24px) saturate(160%);');
    expect(darkBlock).toContain('--sheet-blur: blur(40px) saturate(160%);');
    expect(css).toContain('border: 0.5px solid var(--glass-border);');
    expect(css).toContain('inset 0 1px 0 rgba(255, 255, 255, 0.18)');
  });

  test('glass has a Reduce Transparency / Increase Contrast fallback at alpha .92', () => {
    expect(css).toContain('prefers-reduced-transparency: reduce');
    expect(css).toContain('prefers-contrast: more');
    expect(css).toContain('data-reduce-transparency');
    expect(css).toContain('--glass: rgba(30, 27, 52, 0.92);');
  });

  test('the motion keyframes exist with the README durations', () => {
    for (const name of ['crt', 'scan', 'ripple', 'tracking', 'spin', 'glow', 'wv']) {
      expect(css).toContain(`@keyframes ${name} {`);
    }
    for (const fragment of ["crt: 'crt .55s", "scan: 'scan .8s", "ripple: 'ripple .9s", "tracking: 'tracking 2.4s linear infinite'", "'spin-reel': 'spinner 2.6s linear infinite'"]) {
      expect(tailwind).toContain(fragment);
    }
    expect(css).toContain('animation: glow 3.2s ease-in-out infinite;');
  });

  test('Reduce Motion swaps animation for a 200 ms fade', () => {
    const motion = css.slice(css.indexOf('@media (prefers-reduced-motion: reduce)'));
    expect(motion).toContain('animation: reduced-fade 0.2s ease both;');
  });

  test('the serif is Source Serif 4', () => {
    expect(css).toContain("--font-source-serif: 'Source Serif 4'");
    expect(tailwind).toContain('var(--font-source-serif)');
    expect(css + tailwind).not.toMatch(/newsreader/i);
  });

  test('radii follow the README (sheets 30, cards 18-22)', () => {
    for (const fragment of ["dialog: '22px'", "sheet: '30px'", "card: '18px'"]) {
      expect(tailwind).toContain(fragment);
    }
  });
});

describe('older palettes are gone', () => {
  // v2 cream and ink, and the v4 bronze / warm grey.
  const old = new RegExp(
    [
      '#FAFAF8', '#F0EDE7', '#111110', '#B5311A', '250 250 248', '240 237 231', '17 17 16', '181 49 26', 'rgba\\(17, ?17, ?16',
      '#7A5230', '#5F3F24', '#D6452B', '#F5F4F1', '#201F1B', '122 82 48', '214 69 43', '245 244 241', 'rgba\\(32, ?31, ?27',
    ].join('|'),
    'i',
  );

  function walk(directory: string): string[] {
    return readdirSync(directory).flatMap(name => {
      const path = join(directory, name);
      return statSync(path).isDirectory() ? walk(path) : [path];
    });
  }

  test('no source file uses a cream, v2 or v4 bronze value', () => {
    const offenders = walk(join(root, 'src'))
      .filter(path => /\.(tsx?|css)$/.test(path))
      .filter(path => {
        const text = readFileSync(path, 'utf8');
        return old.test(path.endsWith('globals.css') ? text.replace(/\/\*[\s\S]*?\*\//g, '') : text);
      })
      .map(path => path.slice(root.length + 1));
    expect(offenders).toEqual([]);
  });
});
