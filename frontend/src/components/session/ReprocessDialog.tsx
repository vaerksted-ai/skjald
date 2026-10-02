'use client';

import React, { useEffect, useId, useState } from 'react';
import { WHISPER_LANGUAGES } from '@/components/LanguageSelection';
import { cn } from '@/lib/utils';
import { IosSheet } from '../ios/IosSheet';
import { usePresentation } from '../ios/presentation';

/**
 * "Transcribe and write up again": which language to listen for, then go. The choice is for this
 * run only; it does not change the language the person records in. Parakeet picks the language
 * itself, so it gets no choice.
 */
export function ReprocessDialog({
  open,
  initialLanguage,
  canChooseLanguage,
  onCancel,
  onStart,
}: {
  open: boolean;
  initialLanguage: string;
  canChooseLanguage: boolean;
  onCancel: () => void;
  onStart: (language: string) => void;
}) {
  const onSheet = usePresentation() === 'sheet';
  const [language, setLanguage] = useState(initialLanguage);
  const selectId = useId();
  useEffect(() => {
    if (open) setLanguage(initialLanguage);
  }, [open, initialLanguage]);

  return (
    <IosSheet open={open} onClose={onCancel} label="Transcribe again" width={440}>
      <h2 className="text-[21px] font-bold leading-[1.2] tracking-[-0.025em] text-fg">Transcribe again</h2>
      <p className="mt-2 text-[13.5px] leading-[1.5] text-lede">
        The recording is transcribed from the start and the write-up is written again. The new transcript replaces the
        old one, so corrections and speaker names are lost.
      </p>
      {canChooseLanguage && (
        <>
          <label htmlFor={selectId} className="block pb-2 pt-[18px] font-mono text-eyebrow uppercase text-ink-muted">
            Language spoken
          </label>
          <select
            id={selectId}
            value={language}
            onChange={(e) => setLanguage(e.target.value)}
            className="min-h-11 w-full rounded-[14px] border-[0.5px] border-fg/20 bg-transparent px-3 text-[14.5px] font-semibold text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            {WHISPER_LANGUAGES.map((l) => (
              <option key={l.code} value={l.code} style={{ color: '#000' }}>
                {l.name}
              </option>
            ))}
          </select>
        </>
      )}
      <div className={cn('mt-[18px] flex gap-2.5', !onSheet && 'justify-end')}>
        <button
          type="button"
          onClick={onCancel}
          className={cn(
            'press min-h-11 rounded-full border-[0.5px] border-fg/20 px-[18px] py-[11px] text-[14px] font-semibold text-ink transition-colors hover:bg-surface/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
            onSheet && 'flex-1',
          )}
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={() => onStart(language)}
          className={cn(
            'press min-h-11 rounded-full bg-sunset px-[22px] py-[11px] text-[14px] font-semibold text-on-sunset focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
            onSheet && 'flex-[1.4]',
          )}
        >
          Transcribe again
        </button>
      </div>
    </IosSheet>
  );
}
