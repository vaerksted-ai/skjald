import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';

export interface TranscriptLanguagePreferences {
  default_language: string;
  quick_select_languages: string[];
}

const FALLBACK_PREFERENCES: TranscriptLanguagePreferences = {
  default_language: 'auto',
  quick_select_languages: [],
};

// Read-only view of the default/quick-select transcription language preferences
// (frontend/src-tauri/src/transcript_language_preferences.rs). Settings screens that need
// to mutate these preferences call the underlying commands directly rather than using
// this hook (see TranscriptSettings.tsx).
export function useTranscriptLanguagePreferences(): TranscriptLanguagePreferences {
  const [prefs, setPrefs] = useState<TranscriptLanguagePreferences>(FALLBACK_PREFERENCES);

  useEffect(() => {
    let cancelled = false;
    invoke<TranscriptLanguagePreferences>('get_transcript_language_preferences')
      .then((next) => {
        if (!cancelled) setPrefs(next);
      })
      .catch((error) => {
        console.error('Failed to load transcript language preferences:', error);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return prefs;
}
