'use client';

import { useEffect, useRef, useState } from 'react';
import { Check, Globe } from 'lucide-react';
import { WHISPER_LANGUAGES } from '@/components/LanguageSelection';
import { useTranscriptLanguagePreferences } from '@/hooks/useTranscriptLanguagePreferences';
import { useConfig } from '@/contexts/ConfigContext';

export function languageName(code: string): string {
  return WHISPER_LANGUAGES.find((lang) => lang.code === code)?.name || code;
}

// Short label shown on the collapsed button itself - the popover below shows full names.
function shortLabel(code: string): string {
  if (code === 'auto' || code === 'auto-translate') return 'Auto';
  return code.toUpperCase();
}

// Language picker shown next to the record button on the home page, for choosing the
// language the next recording will be transcribed in. Mirrors the dictation HUD's
// globe-button-opens-a-pill-list interaction (see app/dictation-hud/page.tsx), styled to
// match the main app's card chrome instead of the HUD's floating overlay chrome.
export function TranscriptionLanguageSelector() {
  const { selectedLanguage, setSelectedLanguage } = useConfig();
  const { default_language: defaultLanguage, quick_select_languages: quickSelectLanguages } =
    useTranscriptLanguagePreferences();
  const [open, setOpen] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const handlePointerDown = (event: MouseEvent) => {
      if (containerRef.current && !containerRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener('mousedown', handlePointerDown);
    return () => document.removeEventListener('mousedown', handlePointerDown);
  }, [open]);

  // The default language is always offered alongside the quick-select list (deduplicated),
  // same as the dictation HUD picker, so a user who picks something else can switch back.
  const extraLanguageCodes = [defaultLanguage, ...quickSelectLanguages].filter(
    (code, index, all) =>
      code && code !== 'auto' && code !== 'auto-translate' && all.indexOf(code) === index
  );
  const options = [
    { code: 'auto', name: 'Auto-detect (Original Language)' },
    { code: 'auto-translate', name: 'Auto-detect (Translate to English)' },
    ...extraLanguageCodes.map((code) => ({ code, name: languageName(code) })),
  ];

  const handleSelect = (code: string) => {
    setSelectedLanguage(code);
    setOpen(false);
  };

  return (
    <div ref={containerRef} className="relative flex items-center">
      {open && (
        <div className="absolute bottom-full left-1/2 z-20 mb-2 flex max-h-[280px] w-max min-w-[220px] -translate-x-1/2 flex-col gap-1 overflow-y-auto rounded-2xl border border-border bg-card p-1.5 shadow-lg">
          {options.map((option) => (
            <button
              key={option.code}
              type="button"
              onClick={() => handleSelect(option.code)}
              className="flex items-center justify-between gap-3 whitespace-nowrap rounded-full px-3 py-1.5 text-left text-sm text-foreground transition-colors hover:bg-muted"
            >
              <span>{option.name}</span>
              {selectedLanguage === option.code && <Check className="h-3.5 w-3.5 shrink-0 text-primary" />}
            </button>
          ))}
        </div>
      )}

      <button
        type="button"
        onClick={() => setOpen((value) => !value)}
        aria-label="Change transcription language"
        aria-expanded={open}
        title="Transcription language"
        className="flex h-11 items-center gap-1.5 rounded-full border border-border bg-card px-3 text-foreground shadow-md transition-colors hover:bg-muted"
      >
        <Globe className="h-4 w-4 text-muted-foreground" />
        <span className="text-sm font-medium">{shortLabel(selectedLanguage)}</span>
      </button>
    </div>
  );
}
