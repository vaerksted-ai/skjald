'use client';

import React, { useEffect, useRef, useState } from 'react';
import { ArrowRight, Check, Plus, X } from 'lucide-react';
import { useIsIOSPhone } from '@/hooks/usePlatform';
import { confirmState, holdWarning, jurisdictionLine, ruleLine } from '@/lib/consentFlow';
import type { ConsentWording } from '@/lib/consentWording';
import { interruptionNotice, type InterruptionCause } from '@/lib/interruptionCopy';
import { recordingSession, useRecordingSession, type TypedNote } from '@/lib/recordingSession';
import { formatClock } from './recordingUi';

/**
 * The announcement (design handoff v5, "Consent / announce"): a full screen, not a modal. The
 * serif announcement in the meeting's language, one line of the rule, and Not now / Record.
 * Where everyone must agree (`strict`) it also asks who is in the room and keeps Record
 * disabled ("2 of 4 agreed") until each of them has agreed. The jurisdiction line at the
 * bottom cycles Denmark, Germany, France.
 */
export function IosConsentView({
  wording,
  region,
  strict,
  held,
  ready = true,
  onConfirm,
  onDiscard,
  onCycleRegion,
}: {
  wording: ConsentWording;
  region: string;
  /** Everyone in the room has to agree. */
  strict: boolean;
  /** The backend is really keeping this take in memory until Record. */
  held: boolean;
  /** The recording is live: until then the card is readable but Not now and Record wait. */
  ready?: boolean;
  onConfirm: () => void;
  onDiscard: () => void;
  onCycleRegion: () => void;
}) {
  const phone = useIsIOSPhone();
  const { participants } = useRecordingSession();
  const [draft, setDraft] = useState('');
  const confirm = confirmState(strict, participants);
  const warning = holdWarning(strict, held);

  const add = () => {
    recordingSession.addParticipant(draft);
    setDraft('');
  };

  return (
    <section
      aria-labelledby="consent-title"
      className="absolute inset-0 animate-fade overflow-y-auto bg-page text-fg motion-reduce:animate-none"
    >
      <div
        className={`flex min-h-full flex-col justify-center gap-5 ${phone ? 'px-8 pb-12' : 'mx-auto max-w-[620px] px-[60px] pb-[60px]'}`}
        style={{ paddingTop: phone ? 'calc(env(safe-area-inset-top) + 60px)' : '60px' }}
      >
        <div id="consent-title" className="font-mono text-eyebrow uppercase text-pink">
          Say it out loud, then press Record
        </div>
        <p lang={wording.language} className={`font-serif leading-[1.3] [text-wrap:pretty] ${phone ? 'text-[28px]' : 'text-[36px]'}`}>
          {wording.text}
        </p>
        <p className={`leading-[1.5] text-ink-muted [text-wrap:pretty] ${phone ? 'text-[14px]' : 'text-[15px]'}`}>
          {ruleLine(region, strict)}
        </p>
        {warning && <p className="text-[13px] leading-[1.45] text-pink [text-wrap:pretty]">{warning}</p>}

        {strict && (
          <>
            {participants.length > 0 && (
              <ul aria-label="Who is in the room" className="flex flex-wrap gap-2">
                {participants.map((p) => (
                  <li
                    key={p.name}
                    className={`flex items-center rounded-full border-[0.5px] ${
                      p.agreed ? 'border-pink bg-pink/[0.18]' : 'border-fg/20 bg-fg/5'
                    }`}
                  >
                    <button
                      type="button"
                      aria-pressed={p.agreed}
                      onClick={() => recordingSession.toggleParticipant(p.name)}
                      className="relative flex items-center gap-2 rounded-full py-[9px] pl-2.5 pr-2 text-[14px] font-semibold text-fg before:absolute before:inset-x-0 before:-inset-y-1 before:content-['']"
                    >
                      <span
                        aria-hidden
                        className={`flex h-4 w-4 shrink-0 items-center justify-center rounded-full border-[1.5px] text-on-sunset ${
                          p.agreed ? 'border-pink bg-pink' : 'border-dim'
                        }`}
                      >
                        {p.agreed && <Check className="h-2.5 w-2.5" strokeWidth={3.2} />}
                      </span>
                      <span>{p.name}</span>
                    </button>
                    <button
                      type="button"
                      aria-label={`Remove ${p.name}`}
                      onClick={() => recordingSession.removeParticipant(p.name)}
                      className="relative flex items-center self-stretch rounded-full pl-1 pr-3 text-dim before:absolute before:inset-x-0 before:-inset-y-1 before:content-[''] hover:text-fg"
                    >
                      <X aria-hidden className="h-3.5 w-3.5" strokeWidth={2.2} />
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <div className="flex items-center gap-2">
              <div className="glass flex h-11 min-w-0 flex-1 items-center px-4">
                <input
                  type="text"
                  value={draft}
                  onChange={(e) => setDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') add();
                  }}
                  enterKeyHint="done"
                  aria-label="Add someone"
                  placeholder="Add someone"
                  className="min-w-0 flex-1 bg-transparent text-[16px] text-fg outline-none placeholder:text-dim"
                />
              </div>
              <button
                type="button"
                aria-label="Add to the list"
                onClick={add}
                className="glass flex h-11 w-11 shrink-0 items-center justify-center text-fg"
              >
                <Plus aria-hidden className="h-4 w-4" strokeWidth={2} />
              </button>
            </div>
          </>
        )}

        <div className="mt-2 flex gap-2.5">
          <button
            type="button"
            aria-disabled={!ready}
            onClick={() => {
              if (ready) onDiscard();
            }}
            className={`glass h-14 px-[22px] text-[15px] font-semibold text-fg ${ready ? '' : 'opacity-50'}`}
          >
            Not now
          </button>
          <button
            type="button"
            aria-disabled={!ready || !confirm.enabled}
            onClick={() => {
              if (ready && confirm.enabled) onConfirm();
            }}
            className={`h-14 flex-1 rounded-full text-[16px] font-semibold transition-transform active:scale-[0.98] ${
              ready && confirm.enabled ? 'bg-sunset text-on-sunset shadow-pill' : 'cursor-not-allowed bg-fg/[0.08] text-dim'
            }`}
          >
            {ready ? confirm.label : 'Starting…'}
          </button>
        </div>
        <button
          type="button"
          onClick={onCycleRegion}
          className="-my-1.5 min-h-11 self-start text-[13px] text-dim"
        >
          {jurisdictionLine(region)}
        </button>
      </div>
    </section>
  );
}

/**
 * A call, or another app, took the microphone (the recording is paused), or the battery is
 * low (it carries on). An inline glass card above the controls, not a dialog: nothing is lost,
 * and the one button resumes or keeps going.
 */
export function IosInterruptionNotice({
  cause,
  seconds,
  mac,
  deviceName,
  batteryLevel,
  onPrimary,
}: {
  /** Null: no card. */
  cause: InterruptionCause | null;
  seconds: number;
  mac: boolean;
  /** "iPhone", "iPad", "Mac": named by the battery warning. */
  deviceName: string;
  batteryLevel: number | null;
  /** Resume now (a call) or Keep recording (the battery). */
  onPrimary: () => void;
}) {
  if (!cause) return null;
  const notice = interruptionNotice({ cause, mac, deviceName, batteryLevel, clock: formatClock(seconds) });
  return (
    <div
      role="alert"
      className="mx-7 mb-4 flex animate-rise items-center gap-3 rounded-[20px] border-[0.5px] border-on-sunset/35 bg-on-sunset/[0.14] px-[18px] py-4 on-sunset-glass motion-safe:[animation-duration:.3s]"
    >
      <span className="flex-1 text-[14px] leading-[1.45] [text-wrap:pretty]">{notice.text}</span>
      <button
        type="button"
        onClick={onPrimary}
        className="min-h-11 shrink-0 rounded-full bg-on-sunset px-3.5 text-[14px] font-semibold text-pink"
      >
        {notice.primary}
      </button>
    </div>
  );
}

/**
 * Typed notes while recording (prototype "Your notes"): a glass sheet rising over the controls
 * with the notes so far, each stamped with its moment, and a field. Kept apart from the
 * transcript and merged into the outcome. The grabber closes it.
 */
export function IosRecordingNotes({
  seconds,
  notes,
  onAdd,
  onClose,
}: {
  seconds: number;
  notes: TypedNote[];
  onAdd: (text: string) => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState('');
  const listEnd = useRef<HTMLDivElement>(null);

  useEffect(() => {
    listEnd.current?.scrollIntoView({ block: 'end' });
  }, [notes.length]);

  // Escape hides the notes, wherever the focus is (the field is focused on opening).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  const commit = () => {
    if (!draft.trim()) return;
    onAdd(draft);
    setDraft('');
  };

  return (
    <aside
      aria-label="Your notes"
      className="glass-sheet absolute inset-x-0 bottom-0 z-30 flex max-h-[58%] animate-sheet flex-col rounded-b-none rounded-t-sheet border-b-0 px-7 pt-2 text-fg motion-reduce:animate-none"
      style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 24px)' }}
    >
      <div className="relative">
        <button type="button" onClick={onClose} aria-label="Hide notes" className="mx-auto flex h-11 w-full items-center justify-center">
          <span className="h-[5px] w-[38px] rounded-full bg-dim/50" />
        </button>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close notes"
          className="press absolute right-0 top-1/2 flex h-8 w-8 -translate-y-1/2 items-center justify-center rounded-full text-dim hover:text-fg"
        >
          <X aria-hidden className="h-4 w-4" strokeWidth={2.2} />
        </button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {notes.map((n, i) => (
          <div key={i} className="flex items-baseline gap-3 border-b border-fg/10 py-2.5">
            <span className="shrink-0 font-mono text-[12px] text-cyan">{formatClock(n.t)}</span>
            <span className="flex-1 text-[15px] leading-[1.4]">{n.text}</span>
          </div>
        ))}
        <div ref={listEnd} />
      </div>
      <div className="mt-3.5 flex gap-2">
        <div className="glass flex h-[50px] min-w-0 flex-1 items-center rounded-[14px] px-4">
          <input
            type="text"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') commit();
            }}
            placeholder={`Note at ${formatClock(seconds)}`}
            aria-label="Note"
            autoFocus
            className="min-w-0 flex-1 bg-transparent text-[16px] text-fg outline-none placeholder:text-dim"
          />
        </div>
        <button
          type="button"
          onClick={commit}
          aria-label="Save note"
          className="flex h-[50px] w-[50px] shrink-0 items-center justify-center rounded-[14px] bg-sunset text-on-sunset"
        >
          <ArrowRight aria-hidden className="h-4 w-4" strokeWidth={2.2} />
        </button>
      </div>
    </aside>
  );
}
