import { describe, expect, test } from 'bun:test';
import { resolveTakeSummaryLanguage } from '../../src/lib/takeLanguage';

describe('resolveTakeSummaryLanguage', () => {
  const never = async () => {
    throw new Error('detector must not run');
  };
  test('the pinned default wins and nothing is detected', async () => {
    expect(await resolveTakeSummaryLanguage({ pinned: 'da', transcriptTexts: ['hej'], detect: never })).toBe('da');
  });
  test('detected from the transcript when nothing is pinned', async () => {
    const seen: string[][] = [];
    const detect = async (t: string[]) => (seen.push(t), 'de');
    expect(await resolveTakeSummaryLanguage({ pinned: null, transcriptTexts: ['Guten Tag'], detect })).toBe('de');
    expect(seen).toEqual([['Guten Tag']]);
  });
  test('null with no transcript (a cloud take has no live lines), no detection, or a failing detector', async () => {
    expect(await resolveTakeSummaryLanguage({ pinned: null, transcriptTexts: [], detect: never })).toBeNull();
    expect(await resolveTakeSummaryLanguage({ pinned: '  ', transcriptTexts: ['x'], detect: async () => null })).toBeNull();
    expect(await resolveTakeSummaryLanguage({ pinned: null, transcriptTexts: ['x'], detect: never })).toBeNull();
  });
});
