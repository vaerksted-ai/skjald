'use client';

import { ModelsSettings } from '@/components/ModelsSettings';
import { useConfig } from '@/contexts/ConfigContext';

export default function IosModelsSettingsPage() {
  const { transcriptModelConfig, setTranscriptModelConfig } = useConfig();

  return (
    <div className="px-5 py-6">
      <ModelsSettings
        transcriptModelConfig={transcriptModelConfig}
        setTranscriptModelConfig={setTranscriptModelConfig}
      />
    </div>
  );
}
