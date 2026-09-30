/**
 * "Language of this meeting" (design handoff v5.1, "Recording"): the menu behind the status
 * label on the recording screen. The choice reaches the transcription engine for the lines
 * that follow (`set_recording_language`); what was already said keeps its language, and the
 * outcome language stays in Settings.
 */

export type MeetingLanguage = 'auto' | 'da' | 'en' | 'de';

export interface MeetingLanguageOption {
  id: MeetingLanguage;
  label: string;
  /** Under the label. Auto-detect names what is being heard, so it takes the heard codes. */
  sub: (heard: string[]) => string;
}

const NAMES: Record<string, string> = { da: 'Danish', en: 'English', de: 'German' };

/** "Danish", "Danish and English", "Danish, English and German"; an unknown code stays as written. */
export function languageNames(codes: string[]): string {
  const names = codes.map((c) => NAMES[c.toLowerCase()] ?? c.toUpperCase());
  if (names.length <= 1) return names.join('');
  return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
}

export const MEETING_LANGUAGES: MeetingLanguageOption[] = [
  {
    id: 'auto',
    label: 'Auto-detect',
    sub: (heard) =>
      heard.length ? `Follows whoever speaks. Now hearing ${languageNames(heard)}.` : 'Follows whoever speaks.',
  },
  { id: 'da', label: 'Dansk', sub: () => 'Everything is read as Danish.' },
  { id: 'en', label: 'English', sub: () => 'Everything is read as English.' },
  { id: 'de', label: 'Deutsch', sub: () => 'Everything is read as German.' },
];

export const MEETING_LANGUAGE_FOOTER =
  'Applies from now on. What was already said keeps its language. The outcome language is set in Settings.';

/** The codes the status label shows: the one chosen, or (Auto-detect) the ones heard. */
export function shownLanguages(choice: MeetingLanguage, heard: string[]): string[] {
  return choice === 'auto' ? heard : [choice];
}
