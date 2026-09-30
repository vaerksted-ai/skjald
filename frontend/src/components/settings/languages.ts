import { labelForCode } from '../../lib/summary-languages';

/**
 * The wording and option lists behind Settings > Transcription > Language (design handoff v4,
 * prototype `transcription`). Pure, so the copy can be tested without a DOM.
 */

export interface LanguageEntry {
  code: string;
  name: string;
}

export interface OptionEntry {
  value: string;
  label: string;
}

/** Whisper's two automatic modes. Every other code is a language. */
export const AUTO_DETECT = 'auto';
export const AUTO_TRANSLATE = 'auto-translate';

const AUTO_DETECT_LABEL = 'Auto-detect';
const AUTO_TRANSLATE_LABEL = 'Auto-detect, write in English';

function nameOf(code: string, languages: readonly LanguageEntry[]): string {
  return languages.find((language) => language.code === code)?.name ?? code;
}

/** The value shown on the "Spoken language" row: "Auto-detect", "Danish". */
export function spokenLanguageLabel(code: string, languages: readonly LanguageEntry[]): string {
  if (code === AUTO_DETECT) return AUTO_DETECT_LABEL;
  if (code === AUTO_TRANSLATE) return AUTO_TRANSLATE_LABEL;
  return nameOf(code, languages);
}

/** The row's note. Auto-detect is the prototype's own sentence; the others say what they do. */
export function spokenLanguageDescription(code: string, languages: readonly LanguageEntry[]): string {
  if (code === AUTO_DETECT) return 'Follows whoever is talking, including switches mid-sentence.';
  if (code === AUTO_TRANSLATE) return 'Follows whoever is talking and writes the transcript in English.';
  return `New recordings are transcribed in ${nameOf(code, languages)}.`;
}

/** The picker's list: the two automatic modes first, then the languages A to Z. */
export function spokenLanguageOptions(languages: readonly LanguageEntry[]): OptionEntry[] {
  const rest = languages
    .filter((language) => language.code !== AUTO_DETECT && language.code !== AUTO_TRANSLATE)
    .map((language) => ({ value: language.code, label: language.name }))
    .sort((a, b) => a.label.localeCompare(b.label));
  return [
    { value: AUTO_DETECT, label: AUTO_DETECT_LABEL },
    { value: AUTO_TRANSLATE, label: AUTO_TRANSLATE_LABEL },
    ...rest,
  ];
}

/** Languages a quick-select list may hold: everything except the automatic modes and the default. */
export function quickSelectOptions(languages: readonly LanguageEntry[], defaultLanguage: string): OptionEntry[] {
  return spokenLanguageOptions(languages).filter(
    (option) => option.value !== AUTO_DETECT && option.value !== AUTO_TRANSLATE && option.value !== defaultLanguage,
  );
}

/** "Danish, English", or "None added yet". */
export function quickSelectLine(codes: readonly string[], languages: readonly LanguageEntry[]): string {
  return codes.length === 0 ? 'None added yet' : codes.map((code) => nameOf(code, languages)).join(', ');
}

/**
 * The prototype's "Write outcomes in" chips (SUM_LANGS), with each language in its own name.
 * `auto` writes in whatever language the transcript was spoken in.
 */
export const OUTCOME_CHIP_OPTIONS: readonly (OptionEntry & { code: string | null })[] = [
  { value: 'auto', label: 'Auto', code: null },
  { value: 'da', label: 'Dansk', code: 'da' },
  { value: 'en', label: 'English', code: 'en' },
  { value: 'de', label: 'Deutsch', code: 'de' },
];

/** The fifth chip: opens the full list, and shows the language when it is not one of the four. */
export const OUTCOME_OTHER = 'other';

/**
 * The chips for the pinned outcome language (null is Auto). A language outside the four takes the
 * fifth chip, labelled with its name; otherwise that chip reads "Other…" and opens the full list.
 */
export function outcomeChips(pinned: string | null): { options: OptionEntry[]; value: string } {
  const known = OUTCOME_CHIP_OPTIONS.find((option) => option.code === pinned);
  const four: OptionEntry[] = OUTCOME_CHIP_OPTIONS.map(({ value, label }) => ({ value, label }));
  const otherLabel = known ? 'Other…' : labelForCode(pinned ?? '');
  return {
    options: [...four, { value: OUTCOME_OTHER, label: otherLabel }],
    value: known ? known.value : OUTCOME_OTHER,
  };
}

/** The language a chip stands for; null is Auto, undefined is the "Other…" chip. */
export function outcomeChipCode(value: string): string | null | undefined {
  if (value === OUTCOME_OTHER) return undefined;
  return OUTCOME_CHIP_OPTIONS.find((option) => option.value === value)?.code;
}

/** "6 names and terms the models should know", from the prototype's Vocabulary row. */
export function vocabularyDescription(count: number | null): string {
  if (count === null || count === 0) return 'Names and terms the models should know.';
  if (count === 1) return '1 name or term the models should know';
  return `${count} names and terms the models should know`;
}
