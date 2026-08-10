import { Label } from './ui/label';
import { ModelManager } from './WhisperModelManager';
import { ParakeetModelManager } from './ParakeetModelManager';
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from './ui/select';

export interface TranscriptModelProps {
    provider: 'localWhisper' | 'parakeet' | 'deepgram' | 'elevenLabs' | 'groq' | 'openai';
    model: string;
    apiKey?: string | null;
}

export interface TranscriptModelSettingsProps {
    transcriptModelConfig: TranscriptModelProps;
    setTranscriptModelConfig: (config: TranscriptModelProps) => void;
    onModelSelect?: () => void;
}

// Whisper and Parakeet are both local, offline engines - grouped under one "Built-in AI"
// provider option (mirroring the summarization provider picker's builtin-ai entry), with
// both model lists shown underneath once it's selected. The remaining options aren't wired
// up in the Rust transcription engine yet (see audio/transcription/engine.rs
// validate_transcription_model_ready), so they're shown disabled as a preview of what's planned.
const isBuiltInProvider = (provider: TranscriptModelProps['provider']) =>
    provider === 'localWhisper' || provider === 'parakeet';

export function TranscriptModelSettings({ transcriptModelConfig, setTranscriptModelConfig, onModelSelect }: TranscriptModelSettingsProps) {
    const providerSelectValue = isBuiltInProvider(transcriptModelConfig.provider)
        ? 'builtin-ai'
        : transcriptModelConfig.provider;

    const handleWhisperModelSelect = (modelName: string) => {
        // Always update config when model is selected, regardless of current provider
        // This ensures the model is set when user switches back
        setTranscriptModelConfig({
            ...transcriptModelConfig,
            provider: 'localWhisper', // Ensure provider is set correctly
            model: modelName
        });
        // Close modal after selection
        if (onModelSelect) {
            onModelSelect();
        }
    };

    const handleParakeetModelSelect = (modelName: string) => {
        // Always update config when model is selected, regardless of current provider
        // This ensures the model is set when user switches back
        setTranscriptModelConfig({
            ...transcriptModelConfig,
            provider: 'parakeet', // Ensure provider is set correctly
            model: modelName
        });
        // Close modal after selection
        if (onModelSelect) {
            onModelSelect();
        }
    };

    return (
        <div className="space-y-4">
            <div>
                <Label className="block text-sm font-medium text-muted-foreground mb-3">
                    Transcription Provider
                </Label>
                <Select value={providerSelectValue}>
                    <SelectTrigger className="w-full sm:w-72">
                        <SelectValue placeholder="Select provider" />
                    </SelectTrigger>
                    <SelectContent>
                        <SelectItem value="builtin-ai">Built-in AI (Offline, No API needed)</SelectItem>
                        <SelectItem value="deepgram" disabled>Deepgram (Coming soon)</SelectItem>
                        <SelectItem value="elevenLabs" disabled>ElevenLabs (Coming soon)</SelectItem>
                        <SelectItem value="groq" disabled>Groq (Coming soon)</SelectItem>
                        <SelectItem value="openai" disabled>OpenAI (Coming soon)</SelectItem>
                    </SelectContent>
                </Select>
            </div>

            {isBuiltInProvider(transcriptModelConfig.provider) && (
                <div>
                    <ModelManager
                        selectedModel={transcriptModelConfig.provider === 'localWhisper' ? transcriptModelConfig.model : undefined}
                        onModelSelect={handleWhisperModelSelect}
                        autoSave={true}
                        extraAdvancedContent={
                            <ParakeetModelManager
                                selectedModel={transcriptModelConfig.provider === 'parakeet' ? transcriptModelConfig.model : undefined}
                                onModelSelect={handleParakeetModelSelect}
                                autoSave={true}
                            />
                        }
                    />
                </div>
            )}
        </div>
    );
}
