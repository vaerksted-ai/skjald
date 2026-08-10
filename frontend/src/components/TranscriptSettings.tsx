import { TranscriptLanguageSettings } from './TranscriptLanguageSettings';
import { TranscriptModelSettings, type TranscriptModelSettingsProps } from './TranscriptModelSettings';

export type { TranscriptModelProps } from './TranscriptModelSettings';
export type TranscriptSettingsProps = TranscriptModelSettingsProps;

/**
 * Combined transcription settings (language + model) - kept for the legacy
 * quick-settings modal (SettingsModal, SettingTabs), which shows everything in
 * one place. The full Settings screen instead renders TranscriptLanguageSettings
 * and TranscriptModelSettings separately, under the Language and Models tabs.
 */
export function TranscriptSettings({ transcriptModelConfig, setTranscriptModelConfig, onModelSelect }: TranscriptSettingsProps) {
    return (
        <div className="space-y-4 pb-6">
            <TranscriptLanguageSettings />
            <TranscriptModelSettings
                transcriptModelConfig={transcriptModelConfig}
                setTranscriptModelConfig={setTranscriptModelConfig}
                onModelSelect={onModelSelect}
            />
        </div>
    );
}
