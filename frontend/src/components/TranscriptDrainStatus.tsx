'use client';

import React from 'react';
import type { TranscriptionDrain } from '@/hooks/useTranscriptionDrain';

/** "about 2 min left"; the exact seconds would only jitter with every chunk. */
export function formatDrainEta(seconds: number): string {
  if (seconds < 10) return 'a few seconds left';
  if (seconds < 60) return 'under a minute left';
  return `about ${Math.round(seconds / 60)} min left`;
}

/**
 * What Stop is waiting on: "Transcribing the last lines · 2 of 5 · about 1 min left",
 * and a way out. Renders nothing unless the backend is draining a queue.
 */
export function TranscriptDrainStatus({
  active,
  completed,
  total,
  etaSeconds,
  skipping,
  skip,
  className = '',
}: TranscriptionDrain & { className?: string }) {
  if (!active || total <= 0) return null;

  const parts = [skipping ? 'Skipping the rest' : 'Transcribing the last lines'];
  if (!skipping) {
    if (completed !== null) parts.push(`${Math.min(completed, total)} of ${total}`);
    if (etaSeconds !== null) parts.push(formatDrainEta(etaSeconds));
  }

  return (
    <div className={`flex flex-col items-center gap-3 ${className}`} aria-live="polite">
      <div className="font-mono text-meta text-ink-muted">{parts.join(' · ')}</div>
      {!skipping && (
        <button
          type="button"
          onClick={skip}
          className="rounded-full border-[0.5px] border-ink/[0.18] bg-lift/60 px-[18px] py-2 text-[0.8438rem] font-semibold text-ink hover:border-ink/40"
        >
          Skip transcription
        </button>
      )}
    </div>
  );
}
