'use client';

import { SummaryModelSettings } from '@/components/SummaryModelSettings';
import { TranscriptModelSettings } from '@/components/TranscriptModelSettings';
import { useConfig } from '@/contexts/ConfigContext';
import { outcomeProvidersFor } from '../modelRows';
import { settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';

/**
 * Settings > Transcription > Models (sub-page `models`).
 *
 * Design rows (prototype `models`):
 * - "Downloaded models" ("Kept on this device. Remove the ones you do not use."): one row per
 *   model ("3.1 GB · in use", Remove / Download). Whisper and Parakeet, each with Use, Download,
 *   Cancel and Remove as its state allows (TranscriptModelSettings).
 * - "Model" ("Which model reads the transcript and writes the outcome."): Provider, Model and
 *   "Custom endpoint" (Configure), then a card for what the choice needs: an API key, the custom
 *   endpoint's fields, Ollama's address and models, or the built-in models (SummaryModelSettings).
 *   An iPhone and an iPad offer only the built-in model, sized to the device; the cloud providers
 *   are a desktop option, and choosing one says in words that the transcript text goes there.
 */
export function ModelsPage() {
  const { device } = useSettingsNav();
  const { transcriptModelConfig, setTranscriptModelConfig } = useConfig();
  return (
    <>
      <TranscriptModelSettings
        transcriptModelConfig={transcriptModelConfig}
        setTranscriptModelConfig={setTranscriptModelConfig}
      />
      <SummaryModelSettings providers={outcomeProvidersFor(device)} deviceName={settingsDeviceName(device)} />
    </>
  );
}
