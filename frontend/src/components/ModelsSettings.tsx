'use client';

import { TranscriptModelSettings, type TranscriptModelSettingsProps } from '@/components/TranscriptModelSettings';
import { SummaryModelSettings } from '@/components/SummaryModelSettings';

/**
 * The provider/model settings for both AI pipelines - see LanguageSettings
 * for the equivalent split of the language preferences.
 */
export function ModelsSettings({ transcriptModelConfig, setTranscriptModelConfig }: TranscriptModelSettingsProps) {
  return (
    <div className="space-y-10">
      <div>
        <h3 className="mono-label mb-2 text-muted-foreground">Transcription</h3>
        <TranscriptModelSettings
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
