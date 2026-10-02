import { ModelManager } from './WhisperModelManager';
import { ParakeetModelManager } from './ParakeetModelManager';
import { SettingsCard } from './settings/rows';

export interface TranscriptModelProps {
    provider: 'localWhisper' | 'parakeet' | 'hviske' | 'deepgram' | 'elevenLabs' | 'groq' | 'openai';
    model: string;
    apiKey?: string | null;
}

export interface TranscriptModelSettingsProps {
    transcriptModelConfig: TranscriptModelProps;
    setTranscriptModelConfig: (config: TranscriptModelProps) => void;
    onModelSelect?: () => void;
}

/**
 * The transcription models kept on this device (Settings > Models > "Downloaded models", and the
 * "Speech recognition setup required" dialog): Whisper and Parakeet, both offline, in one card.
 * Only these two engines exist in the core (audio/transcription/engine.rs), so there is no
 * provider to choose here.
 */
export function TranscriptModelSettings({ transcriptModelConfig, setTranscriptModelConfig, onModelSelect }: TranscriptModelSettingsProps) {
    // Always update the config when a model is selected, whatever the current provider, so the
    // model is set when the user switches back. Then let the caller close its dialog.
    const select = (provider: 'localWhisper' | 'parakeet') => (modelName: string) => {
        setTranscriptModelConfig({ ...transcriptModelConfig, provider, model: modelName });
        onModelSelect?.();
    };

    return (
        <SettingsCard title="Downloaded models" description="Kept on this device. Remove the ones you do not use.">
            <ModelManager
                selectedModel={transcriptModelConfig.provider === 'localWhisper' ? transcriptModelConfig.model : undefined}
                onModelSelect={select('localWhisper')}
                autoSave={true}
            >
                <ParakeetModelManager
                    selectedModel={transcriptModelConfig.provider === 'parakeet' ? transcriptModelConfig.model : undefined}
                    onModelSelect={select('parakeet')}
                    autoSave={true}
                />
            </ModelManager>
        </SettingsCard>
    );
}
