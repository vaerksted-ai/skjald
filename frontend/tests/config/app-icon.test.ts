import { describe, expect, test } from 'bun:test';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { Logo, LOGO_REFERENCE, logoGeometry } from '../../src/components/brand/Logo';
import { ICON, catalogContents } from '../../scripts/generate-app-icons.mjs';

const tauri = join(import.meta.dir, '..', '..', 'src-tauri');
const set = join(tauri, 'gen', 'apple', 'Assets.xcassets', 'AppIcon.appiconset');

describe('Logo geometry (Skjald Brand, mark section)', () => {
  test('matches the Brand sheet at 120 / 56 / 32 / 16 px', () => {
    expect(logoGeometry(120)).toEqual({ bar: 10, gap: 9, side: 37.2, centre: 63 });
    expect(logoGeometry(56)).toEqual({ bar: 5, gap: 4.5, side: 17.4, centre: 29.4 });
    expect(logoGeometry(32)).toEqual({ bar: 3, gap: 2.7, side: 9.9, centre: 16.8 });
    expect(logoGeometry(16)).toEqual({ bar: 1.5, gap: 1.5, side: 5, centre: 8.4 });
  });

  test('the centre bar is always the tallest and the bars fit inside the disc', () => {
    for (const size of [12, 16, 24, 40, 56, 80, 120, 200]) {
      const g = logoGeometry(size);
      expect(g.centre).toBeGreaterThan(g.side);
      expect(3 * g.bar + 2 * g.gap).toBeLessThan(size);
      expect(g.centre).toBeLessThan(size);
    }
  });

  test('sizes between the references interpolate, they do not jump', () => {
    const g = logoGeometry(88);
    expect(g.bar).toBeGreaterThan(LOGO_REFERENCE[56].bar);
    expect(g.bar).toBeLessThan(LOGO_REFERENCE[120].bar);
  });

  test('Logo is a component', () => {
    expect(typeof Logo).toBe('function');
  });
});

describe('App icon (Skjald Brand, App icon section)', () => {
  test("geometry is the sheet's 180 px preview", () => {
    expect(ICON.disc / ICON.preview).toBeCloseTo(112 / 180, 6);
    expect([ICON.bar, ICON.side, ICON.centre, ICON.gap]).toEqual([10, 34.7, 58.8, 9]);
    expect(ICON.gradient.stops.map((s: (string | number)[]) => s[1])).toEqual(['#FF9A5B', '#FF4FA3', '#6C3FFF']);
  });

  test('the catalog names dark and tinted 1024 appearances and every file exists', () => {
    const contents = JSON.parse(readFileSync(join(set, 'Contents.json'), 'utf8'));
    expect(contents).toEqual(catalogContents());
    const values = contents.images.flatMap((i: any) => (i.appearances ?? []).map((a: any) => a.value));
    expect(values.sort()).toEqual(['dark', 'tinted']);
    for (const image of contents.images) expect(existsSync(join(set, image.filename))).toBe(true);
  });

  test('every shipped iOS icon is an opaque RGB PNG (colour type 2, no alpha)', () => {
    const contents = JSON.parse(readFileSync(join(set, 'Contents.json'), 'utf8'));
    for (const image of contents.images) {
      const png = readFileSync(join(set, image.filename));
      expect(png.subarray(1, 4).toString()).toBe('PNG');
      expect(png[25]).toBe(2); // IHDR colour type
    }
  });
});
