'use client';

import React, { useEffect, useRef, useState } from 'react';
import { ArrowUp } from 'lucide-react';
import type { ConsentWording } from '@/lib/consentWording';
import type { TypedNote } from '@/lib/recordingSession';
import { BlipDot, formatClock, RecordingCard } from './recordingUi';

/** "Discard these 7 seconds"; past a minute, "Discard these 1:05". */
export function discardLabel(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  if (s < 60) return `Discard these ${s} ${s === 1 ? 'second' : 'seconds'}`;
  return `Discard these ${formatClock(s).replace(/^0/, '')}`;
}

/**
 * Consent card (prototype, release-1 variant): rises over the running
 * recording at start - nothing is lost while it shows. One wording per device
 * region, no jurisdiction tabs, never blocks recording.
 */
export function IosConsentCard({
  open,
  seconds,
  wording,
  onConfirm,
  onDiscard,
}: {
  open: boolean;
  seconds: number;
  wording: ConsentWording;
  onConfirm: () => void;
  onDiscard: () => void;
}) {
  return (
    <RecordingCard open={open} label="Recording announcement">
      <div className="flex items-center gap-[9px] font-mono text-[11px] uppercase tracking-[0.14em] text-record">
        <BlipDot />
        <span>Holding · {formatClock(seconds)}</span>
        {wording.label && <span className="ml-auto text-ink-muted">{wording.label}</span>}
      </div>
      <p lang={wording.language} className="mt-4 font-serif text-[22px] leading-[1.4] text-ink">
        {wording.text}
      </p>
      <p className="mt-2.5 text-[14.5px] leading-normal text-ink-secondary">
        Already recording. Confirm and it is kept, with the announcement logged against this session.
      </p>
      <button
        type="button"
        onClick={onConfirm}
        className="mt-[22px] flex w-full items-center justify-center gap-2.5 rounded-[15px] bg-ink p-[17px] text-[16.5px] font-semibold text-surface transition-opacity active:scale-[0.99] active:opacity-90"
      >
        I announced it — keep recording
      </button>
      <button
        type="button"
        onClick={onDiscard}
        className="mt-2 min-h-11 w-full p-3 text-[14.5px] font-semibold text-ink-secondary transition-colors active:text-ink"
      >
        {discardLabel(seconds)}
      </button>
    </RecordingCard>
  );
}

/** A phone call took the microphone (design handoff §4). */
export function IosInterruptionSheet({
  open,
  seconds,
  onResume,
  onStopAndKeep,
}: {
  open: boolean;
  /** Recorded time kept so far. */
  seconds: number;
  onResume: () => void;
  onStopAndKeep: () => void;
}) {
  const kept = formatClock(seconds);
  return (
    <RecordingCard open={open} label="Recording paused">
      <div className="flex items-center gap-[9px] font-mono text-[11px] uppercase tracking-[0.14em] text-ink-muted">
        <span aria-hidden className="h-2 w-2 rounded-full bg-current" />
        <span>Paused · a call took the microphone</span>
        <span className="ml-auto">Kept · {kept}</span>
      </div>
      <h2 className="mt-3.5 text-[25px] font-bold leading-[1.15] tracking-[-0.03em] text-ink">
        A phone call has the microphone.
      </h2>
      <p className="mt-2.5 font-serif text-[17px] leading-normal text-ink-secondary">
        Skjald kept everything up to this point and resumes on its own when the call ends. Or resume now if the call is
        over.
      </p>
      <div className="mt-[22px] flex flex-col gap-2.5">
        <button
          type="button"
          onClick={onResume}
          className="rounded-field bg-ink p-4 text-[15.5px] font-semibold text-surface active:opacity-90"
        >
          Resume now
        </button>
        <button
          type="button"
          onClick={onStopAndKeep}
          className="rounded-field border-[1.5px] border-hairline p-3.5 text-[15px] font-semibold text-ink active:border-ink-muted active:bg-surface-raised"
        >
          Stop and keep {kept}
        </button>
      </div>
    </RecordingCard>
  );
}

/**
 * Typed notes while recording (prototype "Your notes"): kept separate from the
 * transcript and merged into the outcome. Each note is stamped with its moment.
 */
export function IosRecordingNotes({
  seconds,
  paused,
  notes,
  onAdd,
  onClose,
}: {
  seconds: number;
  paused: boolean;
  notes: TypedNote[];
  onAdd: (text: string) => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState('');
  const listEnd = useRef<HTMLDivElement>(null);

  useEffect(() => {
    listEnd.current?.scrollIntoView({ block: 'end' });
  }, [notes.length]);

  const commit = () => {
    if (!draft.trim()) return;
    onAdd(draft);
    setDraft('');
  };

  return (
    <div
      className="absolute inset-0 z-50 flex animate-rise flex-col bg-surface px-5 motion-reduce:animate-none"
      style={{ paddingTop: 'calc(env(safe-area-inset-top) + 18px)' }}
    >
      <div className="flex items-center justify-between gap-3">
        <div
          className={`flex items-center gap-2 font-mono text-meta uppercase tracking-[0.14em] ${paused ? 'text-ink-muted' : 'text-record'}`}
        >
          <BlipDot pulsing={!paused} />
          <span>{formatClock(seconds)}</span>
        </div>
        <button type="button" onClick={onClose} className="min-h-11 shrink-0 text-[14.5px] font-semibold text-accent">
          Hide notes
        </button>
      </div>
      <div className="pb-1 pt-[22px] font-mono text-eyebrow uppercase text-ink-muted">Your notes</div>
      <div className="flex flex-1 flex-col gap-0.5 overflow-auto">
        {notes.map((n, i) => (
          <div key={i} className="flex gap-3 border-t border-hairline py-[11px]">
            <span className="shrink-0 pt-[3px] font-mono text-[11px] text-ink-muted">{formatClock(n.t)}</span>
            <span className="text-[16px] leading-[1.45] text-ink">{n.text}</span>
          </div>
        ))}
        <div className="border-t border-hairline py-4 font-serif text-[16px] leading-normal text-ink-muted">
          Type what matters. Skjald keeps your words separate from the transcript and merges both into the outcome.
        </div>
        <div ref={listEnd} />
      </div>
      <div
        className="flex items-center gap-2.5 border-t border-hairline pt-3"
        style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 14px)' }}
      >
        <div className="flex min-h-11 flex-1 items-center gap-[9px] rounded-[13px] border-[0.5px] border-ink/[0.16] bg-white/60 px-[13px] shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
          <input
            type="text"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') commit();
            }}
            placeholder={`Note at ${formatClock(seconds)}`}
            autoFocus
            className="min-w-0 flex-1 bg-transparent text-[16px] text-ink outline-none placeholder:text-ink-muted"
          />
        </div>
        <button
          type="button"
          onClick={commit}
          aria-label="Save note"
          className="flex h-11 w-11 items-center justify-center rounded-[13px] bg-ink text-surface active:opacity-90"
        >
          <ArrowUp className="h-[18px] w-[18px]" strokeWidth={2} />
        </button>
      </div>
    </div>
  );
}
