import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from './ui/select';
import { Input } from './ui/input';
import { Button } from './ui/button';
import { Label } from './ui/label';
import { Eye, EyeOff, Lock, Unlock } from 'lucide-react';
import { ModelManager } from './WhisperModelManager';
import { ParakeetModelManager } from './ParakeetModelManager';
import { WHISPER_LANGUAGES } from './LanguageSelection';
import { SettingsGroup, SettingsRow } from './settings/SettingsGroup';
import type { TranscriptLanguagePreferences } from '@/hooks/useTranscriptLanguagePreferences';


export interface TranscriptModelProps {
    provider: 'localWhisper' | 'parakeet' | 'deepgram' | 'elevenLabs' | 'groq' | 'openai';
    model: string;
    apiKey?: string | null;
}

export interface TranscriptSettingsProps {
    transcriptModelConfig: TranscriptModelProps;
    setTranscriptModelConfig: (config: TranscriptModelProps) => void;
    onModelSelect?: () => void;
}

const SELECTABLE_LANGUAGES = WHISPER_LANGUAGES.filter(
    (lang) => lang.code !== 'auto' && lang.code !== 'auto-translate'
).sort((a, b) => a.name.localeCompare(b.name));

function languageName(code: string): string {
    return SELECTABLE_LANGUAGES.find((lang) => lang.code === code)?.name || code;
}

export function TranscriptSettings({ transcriptModelConfig, setTranscriptModelConfig, onModelSelect }: TranscriptSettingsProps) {
    const [apiKey, setApiKey] = useState<string | null>(transcriptModelConfig.apiKey || null);
    const [showApiKey, setShowApiKey] = useState<boolean>(false);
    const [isApiKeyLocked, setIsApiKeyLocked] = useState<boolean>(true);
    const [isLockButtonVibrating, setIsLockButtonVibrating] = useState<boolean>(false);
    const [uiProvider, setUiProvider] = useState<TranscriptModelProps['provider']>(transcriptModelConfig.provider);
    const [recommendedProvider, setRecommendedProvider] = useState<'localWhisper' | 'parakeet' | null>(null);
    const [languagePrefs, setLanguagePrefs] = useState<TranscriptLanguagePreferences | null>(null);
    const [addLanguageValue, setAddLanguageValue] = useState('');

    useEffect(() => {
        invoke<TranscriptLanguagePreferences>('get_transcript_language_preferences')
            .then(setLanguagePrefs)
            .catch((error) => console.error('Failed to load transcript language preferences:', error));
    }, []);

    const updateLanguagePrefs = useCallback(
        async (patch: Partial<Pick<TranscriptLanguagePreferences, 'default_language' | 'quick_select_languages'>>) => {
            if (!languagePrefs) return;
            const previous = languagePrefs;
            setLanguagePrefs({ ...languagePrefs, ...patch });
            try {
                if (patch.default_language !== undefined) {
                    await invoke('set_transcript_default_language', { language: patch.default_language });
                }
                if (patch.quick_select_languages !== undefined) {
                    await invoke('set_transcript_quick_select_languages', { languages: patch.quick_select_languages });
                }
            } catch (error) {
                console.error('Failed to update transcript language preferences:', error);
                setLanguagePrefs(previous);
            }
        },
        [languagePrefs]
    );

    // Sync uiProvider when backend config changes (e.g., after model selection or initial load)
    useEffect(() => {
        setUiProvider(transcriptModelConfig.provider);
    }, [transcriptModelConfig.provider]);

    // Fetch which local engine (Parakeet vs Whisper) is recommended for this system, so the
    // dropdown can label the right option instead of always assuming Parakeet.
    useEffect(() => {
        invoke<{ provider: string; model: string }>('api_get_recommended_transcript_engine')
            .then((recommendation) => {
                if (recommendation.provider === 'localWhisper' || recommendation.provider === 'parakeet') {
                    setRecommendedProvider(recommendation.provider);
                }
            })
            .catch((err) => console.error('Error fetching recommended transcript engine:', err));
    }, []);

    useEffect(() => {
        if (transcriptModelConfig.provider === 'localWhisper' || transcriptModelConfig.provider === 'parakeet') {
            setApiKey(null);
        }
    }, [transcriptModelConfig.provider]);

    const fetchApiKey = async (provider: string) => {
        try {

            const data = await invoke('api_get_transcript_api_key', { provider }) as string;

            setApiKey(data || '');
        } catch (err) {
            console.error('Error fetching API key:', err);
            setApiKey(null);
        }
    };
    const modelOptions = {
        localWhisper: [], // Model selection handled by ModelManager component
        parakeet: [], // Model selection handled by ParakeetModelManager component
        deepgram: ['nova-2-phonecall'],
        elevenLabs: ['eleven_multilingual_v2'],
        groq: ['llama-3.3-70b-versatile'],
        openai: ['gpt-4o'],
    };
    const requiresApiKey = transcriptModelConfig.provider === 'deepgram' || transcriptModelConfig.provider === 'elevenLabs' || transcriptModelConfig.provider === 'openai' || transcriptModelConfig.provider === 'groq';

    const handleInputClick = () => {
        if (isApiKeyLocked) {
            setIsLockButtonVibrating(true);
            setTimeout(() => setIsLockButtonVibrating(false), 500);
        }
    };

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
        <div>
            <div>
                {/* <div className="flex justify-between items-center mb-4">
                    <h3 className="text-lg font-semibold text-gray-900">Transcript Settings</h3>
                </div> */}
                <div className="space-y-4 pb-6">
                    <div>
                        <Label className="block text-sm font-medium text-muted-foreground mb-1">
                            Transcript Model
                        </Label>
                        <div className="flex space-x-2 mx-1">
                            <Select
                                value={uiProvider}
                                onValueChange={(value) => {
                                    const provider = value as TranscriptModelProps['provider'];
                                    setUiProvider(provider);
                                    if (provider !== 'localWhisper' && provider !== 'parakeet') {
                                        fetchApiKey(provider);
                                    }
                                }}
                            >
                                <SelectTrigger className='focus:ring-1 focus:ring-blue-500 focus:border-blue-500'>
                                    <SelectValue placeholder="Select provider" />
                                </SelectTrigger>
                                <SelectContent>
                                    <SelectItem value="parakeet">
                                        ⚡ Parakeet (Real-time{recommendedProvider === 'parakeet' ? ' - Recommended' : ''})
                                    </SelectItem>
                                    <SelectItem value="localWhisper">
                                        🏠 Local Whisper (High Accuracy{recommendedProvider === 'localWhisper' ? ' - Recommended' : ''})
                                    </SelectItem>
                                    {/* <SelectItem value="deepgram">☁️ Deepgram (Backup)</SelectItem>
                                    <SelectItem value="elevenLabs">☁️ ElevenLabs</SelectItem>
                                    <SelectItem value="groq">☁️ Groq</SelectItem>
                                    <SelectItem value="openai">☁️ OpenAI</SelectItem> */}
                                </SelectContent>
                            </Select>

                            {uiProvider !== 'localWhisper' && uiProvider !== 'parakeet' && (
                                <Select
                                    value={transcriptModelConfig.model}
                                    onValueChange={(value) => {
                                        const model = value as TranscriptModelProps['model'];
                                        setTranscriptModelConfig({ ...transcriptModelConfig, provider: uiProvider, model });
                                    }}
                                >
                                    <SelectTrigger className='focus:ring-1 focus:ring-blue-500 focus:border-blue-500'>
                                        <SelectValue placeholder="Select model" />
                                    </SelectTrigger>
                                    <SelectContent>
                                        {modelOptions[uiProvider].map((model) => (
                                            <SelectItem key={model} value={model}>{model}</SelectItem>
                                        ))}
                                    </SelectContent>
                                </Select>
                            )}

                        </div>
                    </div>

                    {uiProvider === 'localWhisper' && (
                        <div className="mt-6">
                            <ModelManager
                                selectedModel={transcriptModelConfig.provider === 'localWhisper' ? transcriptModelConfig.model : undefined}
                                onModelSelect={handleWhisperModelSelect}
                                autoSave={true}
                            />
                        </div>
                    )}

                    {uiProvider === 'parakeet' && (
                        <div className="mt-6">
                            <ParakeetModelManager
                                selectedModel={transcriptModelConfig.provider === 'parakeet' ? transcriptModelConfig.model : undefined}
                                onModelSelect={handleParakeetModelSelect}
                                autoSave={true}
                            />
                        </div>
                    )}


                    {languagePrefs && (
                        <div className="mt-6">
                            <SettingsGroup
                                title="Transcription language"
                                description="The language new meeting recordings start with, plus any quick-select languages offered from the language picker next to the record button and when retranscribing a meeting. Auto-detect is always available there regardless of this list."
                            >
                                <SettingsRow title="Default language" align="start">
                                    <Select
                                        value={languagePrefs.default_language}
                                        onValueChange={(value) => updateLanguagePrefs({ default_language: value })}
                                    >
                                        <SelectTrigger id="transcript-default-language" className="w-full max-w-xs bg-background">
                                            <SelectValue />
                                        </SelectTrigger>
                                        <SelectContent className="max-h-64 overflow-y-auto">
                                            {SELECTABLE_LANGUAGES.map((lang) => (
                                                <SelectItem key={lang.code} value={lang.code}>
                                                    {lang.name}
                                                </SelectItem>
                                            ))}
                                        </SelectContent>
                                    </Select>
                                </SettingsRow>

                                <SettingsRow title="Quick-select languages" align="start">
                                    <div className="flex flex-wrap items-center gap-2 mb-2">
                                        {languagePrefs.quick_select_languages.length === 0 && (
                                            <span className="text-sm text-muted-foreground">None added yet</span>
                                        )}
                                        {languagePrefs.quick_select_languages.map((code) => (
                                            <span
                                                key={code}
                                                className="inline-flex items-center rounded-full border bg-card border-border text-foreground text-sm overflow-hidden"
                                            >
                                                <span className="pl-3 pr-1 py-1">{languageName(code)}</span>
                                                <button
                                                    type="button"
                                                    aria-label={`Remove ${languageName(code)}`}
                                                    onClick={() =>
                                                        updateLanguagePrefs({
                                                            quick_select_languages: languagePrefs.quick_select_languages.filter((c) => c !== code),
                                                        })
                                                    }
                                                    className="pr-2.5 pl-0.5 py-1 leading-none text-muted-foreground hover:text-foreground"
                                                >
                                                    ×
                                                </button>
                                            </span>
                                        ))}
                                    </div>

                                    <div className="flex items-center gap-2">
                                        <Select
                                            value={addLanguageValue || undefined}
                                            onValueChange={(value) => setAddLanguageValue(value)}
                                            disabled={SELECTABLE_LANGUAGES.every(
                                                (lang) =>
                                                    lang.code === languagePrefs.default_language ||
                                                    languagePrefs.quick_select_languages.includes(lang.code)
                                            )}
                                        >
                                            <SelectTrigger className="w-48 bg-background">
                                                <SelectValue placeholder="Add a language…" />
                                            </SelectTrigger>
                                            <SelectContent className="max-h-64 overflow-y-auto">
                                                {SELECTABLE_LANGUAGES.filter(
                                                    (lang) =>
                                                        lang.code !== languagePrefs.default_language &&
                                                        !languagePrefs.quick_select_languages.includes(lang.code)
                                                ).map((lang) => (
                                                    <SelectItem key={lang.code} value={lang.code}>
                                                        {lang.name}
                                                    </SelectItem>
                                                ))}
                                            </SelectContent>
                                        </Select>
                                        <button
                                            type="button"
                                            disabled={!addLanguageValue}
                                            onClick={() => {
                                                if (!addLanguageValue) return;
                                                updateLanguagePrefs({
                                                    quick_select_languages: [...languagePrefs.quick_select_languages, addLanguageValue],
                                                });
                                                setAddLanguageValue('');
                                            }}
                                            className="px-3 py-2 text-sm border border-border rounded-md hover:bg-muted transition-colors disabled:opacity-50 bg-background"
                                        >
                                            Add
                                        </button>
                                    </div>
                                </SettingsRow>
                            </SettingsGroup>
                        </div>
                    )}

                    {requiresApiKey && (
                        <div>
                            <Label className="block text-sm font-medium text-muted-foreground mb-1">
                                API Key
                            </Label>
                            <div className="relative mx-1">
                                <Input
                                    type={showApiKey ? "text" : "password"}
                                    className={`pr-24 focus:ring-1 focus:ring-blue-500 focus:border-blue-500 ${isApiKeyLocked ? 'bg-muted cursor-not-allowed' : ''
                                        }`}
                                    value={apiKey || ''}
                                    onChange={(e) => setApiKey(e.target.value)}
                                    disabled={isApiKeyLocked}
                                    onClick={handleInputClick}
                                    placeholder="Enter your API key"
                                />
                                {isApiKeyLocked && (
                                    <div
                                        onClick={handleInputClick}
                                        className="absolute inset-0 flex items-center justify-center bg-muted bg-opacity-50 rounded-md cursor-not-allowed"
                                    />
                                )}
                                <div className="absolute inset-y-0 right-0 pr-1 flex items-center">
                                    <Button
                                        type="button"
                                        variant="ghost"
                                        size="icon"
                                        onClick={() => setIsApiKeyLocked(!isApiKeyLocked)}
                                        className={`transition-colors duration-200 ${isLockButtonVibrating ? 'animate-vibrate text-red-500' : ''
                                            }`}
                                        title={isApiKeyLocked ? "Unlock to edit" : "Lock to prevent editing"}
                                    >
                                        {isApiKeyLocked ? <Lock className="h-4 w-4" /> : <Unlock className="h-4 w-4" />}
                                    </Button>
                                    <Button
                                        type="button"
                                        variant="ghost"
                                        size="icon"
                                        onClick={() => setShowApiKey(!showApiKey)}
                                    >
                                        {showApiKey ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
                                    </Button>
                                </div>
                            </div>
                        </div>
                    )}
                </div>
            </div>
        </div >
    )
}








