'use client';

import { useEffect, useRef, useState } from 'react';
import { detectTranscriptSummaryLanguage } from '@/lib/summary-language-preferences';
import type { Transcript } from '@/types';

/** The most languages the "Hearing …" line names. */
const MAX_LANGUAGES = 3;

/**
 * The languages heard so far in this recording: the one chosen for it, or - on
 * Auto - the ones detected from the lines as they arrive, in the order they were
 * first heard. Empty until something has been heard.
 */
export function useHeardLanguages(transcripts: Transcript[], selectedLanguage: string): string[] {
  const chosen = selectedLanguage !== 'auto' && selectedLanguage !== 'auto-translate';
  const [detected, setDetected] = useState<string[]>([]);
  const checked = useRef(new Set<string>());

  // A new recording starts with an empty transcript.
  const empty = transcripts.length === 0;
  useEffect(() => {
    if (empty) {
      checked.current.clear();
      setDetected([]);
    }
  }, [empty]);

  useEffect(() => {
    if (chosen) return;
    for (const line of transcripts) {
      if (line.is_partial || checked.current.has(line.id)) continue;
      checked.current.add(line.id);
      detectTranscriptSummaryLanguage([line.text])
        .then(({ language }) => {
          if (language) setDetected((prev) => (prev.includes(language) ? prev : [...prev, language].slice(0, MAX_LANGUAGES)));
        })
        .catch((error) => console.warn('[recording] language detection failed:', error));
    }
  }, [transcripts, chosen]);

  return chosen ? [selectedLanguage] : detected;
}
