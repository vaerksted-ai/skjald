'use client';

import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { LanguageSettings } from '@/components/LanguageSettings';
import { IosSpeakersScreen } from '@/components/ios/settings/IosSpeakersScreen';
import { useConfig } from '@/contexts/ConfigContext';
import { ButtonRow, SettingsCard, SwitchRow, ValueRow } from '../rows';
import { vocabularyDescription } from '../languages';
import { modelsSummaryLine, outcomeRecipient, transcriptionModelName } from '../modelRows';
import { settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';

/**
 * Settings > Transcription. Opens the Vocabulary and Models sub-pages.
 *
 * Design rows (prototype `transcription`):
 * - "Language": ValueRow "Spoken language" ("Follows whoever is talking, including switches
 *   mid-sentence." / "Auto-detect"); ChipsRow "Write outcomes in" (Auto, Dansk, English, Deutsch).
 *   Live in LanguageSettings, which adds the quick-select languages the record button offers and
 *   an "Other…" chip for the languages beyond the four.
 * - "Outcome": SwitchRow "Write it when recording stops"; SwitchRow "Separate speakers" ("Name a
 *   voice once and it is named in every session."). Speakers are always separated on the device,
 *   so there is nothing to switch: the second row is the "Speakers" card, one row per voice.
 *   iPhone writes the outcome every time, so there the first row only says so.
 * - "More": ButtonRow "Vocabulary" ("<n> names and terms the models should know", Edit) opens
 *   `vocabulary`; ButtonRow "Models" ("<models> · on this <device>", Manage) opens `models`.
 */
export function TranscriptionPage() {
  const { device, open } = useSettingsNav();
  const { isAutoSummary, toggleIsAutoSummary, transcriptModelConfig, modelConfig } = useConfig();
  const [vocabularyCount, setVocabularyCount] = useState<number | null>(null);

  useEffect(() => {
    invoke<unknown[]>('list_dictionary_terms')
      .then((terms) => setVocabularyCount(terms.length))
      .catch((error) => console.error('Failed to count the vocabulary:', error));
  }, []);

  const deviceName = settingsDeviceName(device);
  const modelsLine = modelsSummaryLine({
    transcription: transcriptionModelName(transcriptModelConfig.provider, transcriptModelConfig.model),
    outcomeModel: modelConfig.model,
    outcomeProvider: modelConfig.provider,
    recipient: outcomeRecipient(modelConfig),
    deviceName,
  });

  return (
    <>
      <LanguageSettings />

      <SettingsCard title="Outcome">
        {device === 'iphone' ? (
          <ValueRow
            title="Write it when recording stops"
            description="The iPhone always writes the outcome as soon as a recording stops."
            value="Always"
          />
        ) : (
          <SwitchRow
            title="Write it when recording stops"
            checked={isAutoSummary}
            onCheckedChange={toggleIsAutoSummary}
          />
        )}
      </SettingsCard>

      <IosSpeakersScreen meetingId={null} hideDone />

      <SettingsCard title="More">
        <ButtonRow
          title="Vocabulary"
          description={vocabularyDescription(vocabularyCount)}
          actionLabel="Edit"
          onAction={() => open('vocabulary')}
        />
        <ButtonRow title="Models" description={modelsLine} actionLabel="Manage" onAction={() => open('models')} />
      </SettingsCard>
    </>
  );
}
