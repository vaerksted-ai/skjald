'use client';

import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { WHISPER_LANGUAGES } from './LanguageSelection';
import { LANGUAGE_OPTIONS } from '@/lib/summary-languages';
import { useRecentLanguages } from '@/hooks/useRecentLanguages';
import type { TranscriptLanguagePreferences } from '@/hooks/useTranscriptLanguagePreferences';
import { ButtonRow, ChipsRow, SettingsCard, ValueRow } from './settings/rows';
import { OptionDialog } from './settings/OptionDialog';
import {
  outcomeChipCode,
  outcomeChips,
  quickSelectLine,
  quickSelectOptions,
  spokenLanguageDescription,
  spokenLanguageLabel,
  spokenLanguageOptions,
} from './settings/languages';

const LOADING: TranscriptLanguagePreferences = { default_language: 'auto', quick_select_languages: [] };

type Picker = 'spoken' | 'quick' | 'outcome' | null;

/**
 * Settings > Transcription > "Language" (prototype `transcription`): the language new recordings
 * are transcribed in, the quick-select languages the record button, "transcribe again" and the
 * dictation bar offer, and the language outcomes are written in.
 *
 * Two stores sit behind it. The transcription default and the quick-select list are the Tauri
 * `transcript_language_preferences` (dictation reads them too). The outcome language is the
 * pinned summary default (localStorage, `useRecentLanguages`), which is applied to each new
 * session when recording stops; Auto leaves it unpinned, so the outcome follows the language
 * detected in the transcript. The quick-select list is mirrored into the summary picker's recents.
 */
export function LanguageSettings() {
  const [prefs, setPrefs] = useState<TranscriptLanguagePreferences | null>(null);
  const [picker, setPicker] = useState<Picker>(null);
  const { pinned, setPinned, setRecents } = useRecentLanguages();

  useEffect(() => {
    invoke<TranscriptLanguagePreferences>('get_transcript_language_preferences')
      .then((loaded) => {
        setPrefs(loaded);
        setRecents(loaded.quick_select_languages);
      })
      .catch((error) => console.error('Failed to load language preferences:', error));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const update = useCallback(
    async (patch: Partial<Pick<TranscriptLanguagePreferences, 'default_language' | 'quick_select_languages'>>) => {
      if (!prefs) return;
      const previous = prefs;
      setPrefs({ ...prefs, ...patch });
      try {
        if (patch.default_language !== undefined) {
          await invoke('set_transcript_default_language', { language: patch.default_language });
        }
        if (patch.quick_select_languages !== undefined) {
          await invoke('set_transcript_quick_select_languages', { languages: patch.quick_select_languages });
          setRecents(patch.quick_select_languages);
        }
      } catch (error) {
        console.error('Failed to update language preferences:', error);
        setPrefs(previous);
      }
    },
    [prefs, setRecents],
  );

  const current = prefs ?? LOADING;
  // The pinned language is read from localStorage, so it is only shown once mounted (prefs loaded).
  const chips = outcomeChips(prefs ? pinned : null);
  const quick = current.quick_select_languages;

  return (
    <>
      <SettingsCard title="Language">
        <ValueRow
          title="Spoken language"
          description={spokenLanguageDescription(current.default_language, WHISPER_LANGUAGES)}
          value={spokenLanguageLabel(current.default_language, WHISPER_LANGUAGES)}
          onPress={prefs ? () => setPicker('spoken') : undefined}
        />
        <ButtonRow
          title="Quick-select languages"
          description="Offered next to Record, when transcribing again and from the dictation bar."
          actionLabel="Edit"
          disabled={!prefs}
          onAction={() => setPicker('quick')}
        >
          <div className="mt-1.5 text-[12.5px] leading-[1.45] text-ink">{quickSelectLine(quick, WHISPER_LANGUAGES)}</div>
        </ButtonRow>
        <ChipsRow
          title="Write outcomes in"
          options={chips.options}
          value={chips.value}
          onValueChange={(value) => {
            const code = outcomeChipCode(value);
            if (code === undefined) setPicker('outcome');
            else setPinned(code);
          }}
        />
      </SettingsCard>

      <OptionDialog
        open={picker === 'spoken'}
        onOpenChange={(open) => !open && setPicker(null)}
        title="Spoken language"
        options={spokenLanguageOptions(WHISPER_LANGUAGES)}
        selected={[current.default_language]}
        onChange={(value) => update({ default_language: value })}
      />
      <OptionDialog
        open={picker === 'quick'}
        onOpenChange={(open) => !open && setPicker(null)}
        title="Quick-select languages"
        description="Offered next to Record, when transcribing again and from the dictation bar. Auto-detect is always there."
        multiple
        options={quickSelectOptions(WHISPER_LANGUAGES, current.default_language)}
        selected={quick}
        onChange={(value) =>
          update({
            quick_select_languages: quick.includes(value) ? quick.filter((c) => c !== value) : [...quick, value],
          })
        }
      />
      <OptionDialog
        open={picker === 'outcome'}
        onOpenChange={(open) => !open && setPicker(null)}
        title="Write outcomes in"
        options={LANGUAGE_OPTIONS.map((option) => ({ value: option.code, label: option.label }))}
        selected={pinned ? [pinned] : []}
        onChange={setPinned}
      />
    </>
  );
}
