'use client';

import React, { useEffect, useId, useState } from 'react';
import { WHISPER_LANGUAGES } from '@/components/LanguageSelection';
import { cn } from '@/lib/utils';
import type { ReprocessEngine } from '@/lib/reprocessEngine';
import { IosSheet } from '../ios/IosSheet';
import { usePresentation } from '../ios/presentation';

/**
 * "Reprocess": which language was spoken, then go. The language also picks the
 * engine (Danish goes to hviske when it is installed), and the sheet says which one will run. The
 * choice is for this run only; it does not change the language the person records in.
 */
export function ReprocessDialog({
  open,
  initialLanguage,
  engineFor,
  onCancel,
  onStart,
}: {
  open: boolean;
  initialLanguage: string;
  engineFor: (language: string) => ReprocessEngine;
  onCancel: () => void;
  onStart: (language: string) => void;
}) {
  const onSheet = usePresentation() === 'sheet';
  const [language, setLanguage] = useState(initialLanguage);
  const selectId = useId();
  const engine = engineFor(language);
  useEffect(() => {
    if (open) setLanguage(initialLanguage);
  }, [open, initialLanguage]);

  return (
    <IosSheet open={open} onClose={onCancel} label="Reprocess" width={440}>
      <h2 className="text-[1.3125rem] font-bold leading-[1.2] tracking-[-0.025em] text-fg">Reprocess</h2>
      <p className="mt-2 text-[0.8438rem] leading-[1.5] text-lede">
        The recording is transcribed from the start, who spoke is worked out again, and the write-up is written again.
        The new transcript replaces the old one. Corrections stay on the lines that cover the same moment; a voice you
        named is recognised again, the others are named again.
      </p>
      <label htmlFor={selectId} className="block pb-2 pt-[18px] font-mono text-eyebrow uppercase text-ink-muted">
        Language spoken
      </label>
      <select
        id={selectId}
        value={language}
        onChange={(e) => setLanguage(e.target.value)}
        className="min-h-11 w-full rounded-[14px] border-[0.5px] border-fg/20 bg-transparent px-3 text-[0.9062rem] font-semibold text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        {WHISPER_LANGUAGES.map((l) => (
          <option key={l.code} value={l.code} style={{ color: '#000' }}>
            {l.name}
          </option>
        ))}
      </select>
      <p className="mt-2 text-[0.8125rem] leading-[1.5] text-lede" aria-live="polite">
        Transcribed with {engine.label}.
        {engine.note ? <span className="block text-pink">{engine.note}</span> : null}
      </p>
      <div className={cn('mt-[18px] flex gap-2.5', !onSheet && 'justify-end')}>
        <button
          type="button"
          onClick={onCancel}
          className={cn(
            'press min-h-11 rounded-full border-[0.5px] border-fg/20 px-[18px] py-[11px] text-[0.875rem] font-semibold text-ink transition-colors hover:bg-surface/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
            onSheet && 'flex-1',
          )}
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={() => onStart(language)}
          className={cn(
            'press min-h-11 rounded-full bg-sunset-deep px-[22px] py-[11px] text-[0.875rem] font-semibold text-on-sunset focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
            onSheet && 'flex-[1.4]',
          )}
        >
          Reprocess
        </button>
      </div>
    </IosSheet>
  );
}
