import { labelForCode } from '../../lib/summary-languages';

/**
 * The wording and option lists behind Settings > Language (design handoff v5, prototype
 * `lang`): the language the outcome is written in. Pure, so the copy can be tested without a DOM.
 *
 * Only the outcome has a language to choose. Transcription is automatic: Skjald hears the
 * language on its own, including switches mid-meeting.
 */

export interface OptionEntry {
  value: string;
  label: string;
}

/**
 * The prototype's outcome languages (SUM_LANGS), each in its own name. `auto` writes in
 * whatever language the transcript was spoken in.
 */
export const OUTCOME_CHIP_OPTIONS: readonly (OptionEntry & { code: string | null })[] = [
  { value: 'auto', label: 'Auto', code: null },
  { value: 'da', label: 'Dansk', code: 'da' },
  { value: 'en', label: 'English', code: 'en' },
  { value: 'de', label: 'Deutsch', code: 'de' },
];

/** The fifth option: opens the full list, and shows the language when it is not one of the four. */
export const OUTCOME_OTHER = 'other';

/**
 * The options for the pinned outcome language (null is Auto). A language outside the four takes
 * the fifth option, labelled with its name; otherwise that option reads "Other…" and opens the
 * full list.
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

/** The language an option stands for; null is Auto, undefined is the "Other…" option. */
export function outcomeChipCode(value: string): string | null | undefined {
  if (value === OUTCOME_OTHER) return undefined;
  return OUTCOME_CHIP_OPTIONS.find((option) => option.value === value)?.code;
}

/** The prototype's first row: "Same as the meeting" is the one that follows the transcript. */
export const SAME_AS_MEETING = 'Same as the meeting';

/**
 * `outcomeChips`' options as the radio list shows them: Auto is "Same as the meeting", and the
 * fifth row says it opens the full list while it is still "Other…".
 */
export function outcomeLanguageOptions(
  options: readonly OptionEntry[],
): { value: string; label: string; description?: string }[] {
  return options.map((option) => {
    if (option.value === 'auto') return { value: option.value, label: SAME_AS_MEETING };
    if (option.value === OUTCOME_OTHER && option.label === 'Other…') {
      return { ...option, description: 'Pick from the full list.' };
    }
    return { ...option };
  });
}

/**
 * The grey value of General's "Meeting language" row: "Auto" while transcription follows whoever
 * speaks (the config's `auto`), else the language's name ("Danish").
 */
export function spokenLanguageValue(selected: string): string {
  return selected === 'auto' ? 'Auto' : labelForCode(selected);
}
