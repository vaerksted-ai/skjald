import type { DictionaryEntry } from '@/services/vocabularyService';

/**
 * The rules of the Vocabulary page, kept free of React so they can be tested on their own:
 * what counts as the same word, the order the list is kept in, and the count's wording.
 */

/** A word as typed: trimmed, inner runs of whitespace as one space. */
export function normalizeTerm(raw: string): string {
  return raw.trim().replace(/\s+/g, ' ');
}

/** Two entries are the same word when they differ only in case or spacing. */
export function sameTerm(a: string, b: string): boolean {
  return normalizeTerm(a).toLowerCase() === normalizeTerm(b).toLowerCase();
}

/** The entry holding this word, ignoring `exceptId` (the one being renamed). */
export function findTerm<T extends Pick<DictionaryEntry, 'id' | 'term'>>(
  terms: readonly T[],
  raw: string,
  exceptId?: string,
): T | undefined {
  return terms.find((t) => t.id !== exceptId && sameTerm(t.term, raw));
}

/** A to Z, ignoring case and accents, so a word can be found by eye. */
export function sortTerms<T extends Pick<DictionaryEntry, 'term'>>(terms: readonly T[]): T[] {
  return [...terms].sort((a, b) => a.term.localeCompare(b.term, undefined, { sensitivity: 'base' }));
}

/** The list with `entry` in it: an entry with the same id or the same word is replaced, never doubled. */
export function withTerm<T extends Pick<DictionaryEntry, 'id' | 'term'>>(terms: readonly T[], entry: T): T[] {
  return sortTerms([...terms.filter((t) => t.id !== entry.id && !sameTerm(t.term, entry.term)), entry]);
}

/** "3 words kept", "1 word kept". Prototype: "<n> words kept". */
export function wordsKeptTitle(count: number): string {
  if (count <= 0) return 'No words kept';
  return `${count} ${count === 1 ? 'word' : 'words'} kept`;
}

/** What sits under a word: what the engine wrote before it was taught, when that is known. */
export function termDescription(entry: Pick<DictionaryEntry, 'misheard'>): string | undefined {
  const misheard = entry.misheard?.trim();
  return misheard ? `Heard as “${misheard}”` : undefined;
}
