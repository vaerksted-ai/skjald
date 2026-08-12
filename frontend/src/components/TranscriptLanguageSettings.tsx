import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from './ui/select';
import { WHISPER_LANGUAGES } from './LanguageSelection';
import { SettingsGroup, SettingsRow } from './settings/SettingsGroup';
import type { TranscriptLanguagePreferences } from '@/hooks/useTranscriptLanguagePreferences';

const SELECTABLE_LANGUAGES = WHISPER_LANGUAGES.filter(
    (lang) => lang.code !== 'auto' && lang.code !== 'auto-translate'
).sort((a, b) => a.name.localeCompare(b.name));

function languageName(code: string): string {
    return SELECTABLE_LANGUAGES.find((lang) => lang.code === code)?.name || code;
}

export function TranscriptLanguageSettings() {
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

    if (!languagePrefs) return null;

    return (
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
    );
}
