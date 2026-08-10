'use client';

import { TranscriptSettings, TranscriptSettingsProps } from '@/components/TranscriptSettings';
import { SummaryModelSettings } from '@/components/SummaryModelSettings';

/**
 * Merged "Models" settings: transcription and summary configs are stored and
 * saved separately (see TranscriptSettings / SummaryModelSettings), but they
 * expose the same shape of controls - a language and a model/provider - so
 * they live under one settings entry instead of two near-identical ones.
 */
export function ModelsSettings({ transcriptModelConfig, setTranscriptModelConfig }: TranscriptSettingsProps) {
  return (
    <div className="space-y-10">
      <div>
        <h3 className="mono-label mb-2 text-muted-foreground">Transcription</h3>
        <TranscriptSettings
          transcriptModelConfig={transcriptModelConfig}
          setTranscriptModelConfig={setTranscriptModelConfig}
        />
      </div>
      <div>
        <h3 className="mono-label mb-2 text-muted-foreground">Summary</h3>
        <SummaryModelSettings />
      </div>
    </div>
  );
}
