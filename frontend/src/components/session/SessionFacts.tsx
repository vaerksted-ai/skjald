'use client';

import React from 'react';
import { factsParts } from './sessionFormat';

/**
 * The facts under the session title: "Dansk, English  3 of 4 speakers named
 * 2 notes · 3 markers  Details". The whole line is one button that opens the
 * Details panel (iPad/Mac) or sheet (iPhone). `languages` are readable names
 * ("Danish"), as `useSessionDetails().facts` gives them; a zero count is left out.
 */
export function SessionFacts({
  languages,
  speakersNamed,
  speakersTotal,
  notes,
  markers,
  onOpenDetails,
}: {
  languages: string[];
  speakersNamed: number;
  speakersTotal: number;
  notes: number;
  markers: number;
  onOpenDetails: () => void;
}) {
  const parts = factsParts({ languages, speakersNamed, speakersTotal, notes, markers });
  return (
    <button
      type="button"
      onClick={onOpenDetails}
      className="relative mt-3 flex flex-wrap items-center gap-x-3.5 gap-y-1.5 p-0 text-left text-[13.5px] text-ink-secondary after:absolute after:-inset-y-3 after:inset-x-0 after:content-[''] hover:text-ink"
    >
      {parts.map((part) => (
        <span key={part}>{part}</span>
      ))}
      <span className="font-semibold text-accent">Details</span>
    </button>
  );
}
