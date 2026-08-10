'use client';

import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from './ui/select';
import { DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuContent, DropdownMenuTrigger } from './ui/dropdown-menu';
import { WHISPER_LANGUAGES } from './LanguageSelection';
import { LANGUAGE_OPTIONS, normaliseLanguageCode } from '@/lib/summary-languages';
import { useRecentLanguages } from '@/hooks/useRecentLanguages';
import { SettingsGroup, SettingsRow } from './settings/SettingsGroup';
import type { TranscriptLanguagePreferences } from '@/hooks/useTranscriptLanguagePreferences';

// Transcription (Whisper) and summary (LLM prompt) support different language sets - the
// LLM side is the more restrictive one (~30 codes, see language_name_from_code in
// frontend/src-tauri/src/summary/processor.rs), so the shared picker offers their
// intersection rather than Whisper's full ~100-language list.
const SHARED_CODES = new Set(LANGUAGE_OPTIONS.map((o) => o.code));
const SHARED_LANGUAGES = WHISPER_LANGUAGES
    .filter((lang) => SHARED_CODES.has(lang.code))
    .sort((a, b) => a.name.localeCompare(b.name));

function languageName(code: string): string {
    return SHARED_LANGUAGES.find((lang) => lang.code === code)?.name || code;
}

/**
 * One default-language + quick-select picker shared by transcription, summary
 * generation, and dictation, since these settings previously duplicated the same
 * "default + quick picks" shape in up to three places. This writes through to both
 * underlying stores - the Tauri-backed transcript_language_preferences (source of
 * truth, shown here, and also what dictation now reads) and the localStorage-backed
 * summary pinned/recents (kept in lockstep via useRecentLanguages) - so the
 * per-meeting summary language picker, the record-button language picker, and the
 * dictation HUD's globe picker all see the same choices. Left untouched: per-meeting
 * Summary Language overrides, and summary's "Auto" behavior (still detects language
 * from transcript content rather than deferring to this default).
 */
export function LanguageSettings() {
    const [languagePrefs, setLanguagePrefs] = useState<TranscriptLanguagePreferences | null>(null);
    const { setPinned, setRecents } = useRecentLanguages();

    useEffect(() => {
        invoke<TranscriptLanguagePreferences>('get_transcript_language_preferences')
            .then((prefs) => {
                setLanguagePrefs(prefs);
                // Keep the summary side in lockstep even if the user doesn't touch
                // anything this visit - covers values saved before this merge.
                setPinned(normaliseLanguageCode(prefs.default_language));
                setRecents(prefs.quick_select_languages);
            })
            .catch((error) => console.error('Failed to load language preferences:', error));
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []);

    const updateLanguagePrefs = useCallback(
        async (patch: Partial<Pick<TranscriptLanguagePreferences, 'default_language' | 'quick_select_languages'>>) => {
            if (!languagePrefs) return;
            const previous = languagePrefs;
            setLanguagePrefs({ ...languagePrefs, ...patch });
            try {
                if (patch.default_language !== undefined) {
                    await invoke('set_transcript_default_language', { language: patch.default_language });
                    setPinned(normaliseLanguageCode(patch.default_language));
                }
                if (patch.quick_select_languages !== undefined) {
                    await invoke('set_transcript_quick_select_languages', { languages: patch.quick_select_languages });
                    setRecents(patch.quick_select_languages);
                }
            } catch (error) {
                console.error('Failed to update language preferences:', error);
                setLanguagePrefs(previous);
            }
        },
        [languagePrefs, setPinned, setRecents]
    );

    if (!languagePrefs) return null;

    return (
        <SettingsGroup
            title="Language"
            description="Used for transcription, AI summaries, and dictation: the language new meeting recordings, summaries, and dictation sessions start with, plus quick-select languages offered from the language picker next to the record button, when retranscribing, when generating a summary, and from the dictation bar's globe icon."
        >
            <SettingsRow title="Default language" align="start">
                <Select
                    value={languagePrefs.default_language}
                    onValueChange={(value) => updateLanguagePrefs({ default_language: value })}
                >
                    <SelectTrigger id="language-default" className="w-full max-w-xs bg-background">
                        <SelectValue />
                    </SelectTrigger>
                    <SelectContent className="max-h-64 overflow-y-auto">
                        {SHARED_LANGUAGES.map((lang) => (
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

                <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                        <button
                            type="button"
                            disabled={SHARED_LANGUAGES.every((lang) => lang.code === languagePrefs.default_language)}
                            className="inline-flex items-center gap-1 rounded-full border border-dashed border-border px-3 py-1 text-sm text-muted-foreground hover:border-border hover:text-foreground disabled:cursor-not-allowed disabled:opacity-50"
                        >
                            ＋ Add languages
                        </button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="start" className="max-h-64 overflow-y-auto">
                        {SHARED_LANGUAGES.filter((lang) => lang.code !== languagePrefs.default_language).map((lang) => (
                            <DropdownMenuCheckboxItem
                                key={lang.code}
                                checked={languagePrefs.quick_select_languages.includes(lang.code)}
                                onSelect={(event) => event.preventDefault()}
                                onCheckedChange={(checked) =>
                                    updateLanguagePrefs({
                                        quick_select_languages: checked
                                            ? [...languagePrefs.quick_select_languages, lang.code]
                                            : languagePrefs.quick_select_languages.filter((c) => c !== lang.code),
                                    })
                                }
                            >
                                {lang.name}
                            </DropdownMenuCheckboxItem>
                        ))}
                    </DropdownMenuContent>
                </DropdownMenu>
            </SettingsRow>
        </SettingsGroup>
    );
}
