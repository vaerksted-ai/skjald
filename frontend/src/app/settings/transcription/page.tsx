'use client';

import { TranscriptSettings } from '@/components/TranscriptSettings';
import { useConfig } from '@/contexts/ConfigContext';

export default function IosTranscriptionSettingsPage() {
  const { transcriptModelConfig, setTranscriptModelConfig } = useConfig();

  return (
    <div className="px-4 py-6">
      <TranscriptSettings
        transcriptModelConfig={transcriptModelConfig}
        setTranscriptModelConfig={setTranscriptModelConfig}
      />
    </div>
  );
}
