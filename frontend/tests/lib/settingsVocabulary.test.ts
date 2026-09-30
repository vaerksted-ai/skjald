import { describe, expect, test } from 'bun:test';

import {
  findTerm,
  normalizeTerm,
  sameTerm,
  sortTerms,
  termDescription,
  withTerm,
  wordsKeptTitle,
} from '../../src/components/settings/vocabulary';

const entry = (id: string, term: string) => ({ id, term });

describe('normalizeTerm and sameTerm', () => {
  test('trims and collapses spacing', () => {
    expect(normalizeTerm('  Bergman   &  Co ')).toBe('Bergman & Co');
    expect(normalizeTerm('   ')).toBe('');
  });

  test('the same word differs only in case or spacing', () => {
    expect(sameTerm('Bergman & Co', ' bergman  & co')).toBe(true);
    expect(sameTerm('Maskin', 'Maskine')).toBe(false);
  });
});

describe('findTerm', () => {
  const terms = [entry('1', 'Maskin'), entry('2', 'Vaerksted')];

  test('finds a word however it is typed', () => {
    expect(findTerm(terms, ' maskin ')?.id).toBe('1');
    expect(findTerm(terms, 'Werkstatt')).toBeUndefined();
  });

  test('ignores the entry being renamed', () => {
    expect(findTerm(terms, 'MASKIN', '1')).toBeUndefined();
    expect(findTerm(terms, 'maskin', '2')?.id).toBe('1');
  });
});

describe('sortTerms', () => {
  test('is A to Z without regard to case or accents, and leaves the input alone', () => {
    const input = [entry('1', 'werkstatt'), entry('2', 'Émile'), entry('3', 'Bergman'), entry('4', 'ingest')];
    expect(sortTerms(input).map((t) => t.term)).toEqual(['Bergman', 'Émile', 'ingest', 'werkstatt']);
    expect(input[0].term).toBe('werkstatt');
  });
});

describe('withTerm', () => {
  test('adds in order', () => {
    const next = withTerm([entry('1', 'Bergman'), entry('3', 'Werkstatt')], entry('2', 'Maskin'));
    expect(next.map((t) => t.term)).toEqual(['Bergman', 'Maskin', 'Werkstatt']);
  });

  test('a word that is already there is not doubled, whether the backend returns its id or a case variant', () => {
    const terms = [entry('1', 'Bergman'), entry('2', 'Maskin')];
    expect(withTerm(terms, entry('2', 'Maskin'))).toHaveLength(2);
    expect(withTerm(terms, entry('9', 'maskin')).map((t) => t.id)).toEqual(['1', '9']);
  });

  test('a rename keeps one entry under its new spelling', () => {
    const next = withTerm([entry('1', 'Bergman'), entry('2', 'Maskin')], entry('1', 'Bergmann'));
    expect(next.map((t) => t.term)).toEqual(['Bergmann', 'Maskin']);
  });
});

describe('copy', () => {
  test('counts the words kept', () => {
    expect(wordsKeptTitle(6)).toBe('6 words kept');
    expect(wordsKeptTitle(1)).toBe('1 word kept');
    expect(wordsKeptTitle(0)).toBe('No words kept');
  });

  test('says what a word was heard as, only when known', () => {
    expect(termDescription({ misheard: 'Bergmann' })).toBe('Heard as “Bergmann”');
    expect(termDescription({ misheard: ' ' })).toBeUndefined();
    expect(termDescription({ misheard: null })).toBeUndefined();
  });
});
