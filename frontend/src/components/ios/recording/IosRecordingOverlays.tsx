'use client';

import React, { useEffect, useRef, useState } from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { ArrowRight, Check, Plus, X } from 'lucide-react';
import { announcementHint, confirmState } from '@/lib/consentFlow';
import type { ConsentWording } from '@/lib/consentWording';
import { interruptionCopy, type InterruptionCause } from '@/lib/interruptionCopy';
import { recordingSession, useRecordingSession, type TypedNote } from '@/lib/recordingSession';
import { BlipDot, formatClock, RecordingDialog } from './recordingUi';

/** The dialog's own buttons (prototype: 1.5px line, radius 12; the ink one fills). */
const SECONDARY_BUTTON =
  'min-h-11 rounded-button border-[1.5px] border-hairline bg-transparent text-[14px] font-semibold text-ink transition-colors hover:border-ink-muted hover:bg-surface';
const PRIMARY_BUTTON = 'min-h-11 rounded-button bg-ink font-semibold text-paper transition-colors hover:bg-ink-hover';
const FIELD =
  'flex h-11 min-w-0 flex-1 items-center rounded-[11px] border-[0.5px] border-ink/[0.16] bg-lift/70 px-3 shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]';

/**
 * The announcement card (design handoff v4): it rises over a recording that is
 * already running and asks the user to read the announcement out and confirm.
 * Where everyone must agree (`strict`) it also asks who is in the room and
 * keeps Confirm disabled until each of them has agreed. Escape discards the take.
 */
export function IosConsentCard({
  open,
  seconds,
  wording,
  strict,
  held,
  onConfirm,
  onDiscard,
}: {
  open: boolean;
  seconds: number;
  wording: ConsentWording;
  /** Everyone in the room has to agree. */
  strict: boolean;
  /** The backend is really keeping this take in memory until the card is confirmed. */
  held: boolean;
  onConfirm: () => void;
  onDiscard: () => void;
}) {
  const { participants } = useRecordingSession();
  const [draft, setDraft] = useState('');
  const confirmButton = useRef<HTMLButtonElement>(null);
  const addField = useRef<HTMLInputElement>(null);
  const confirm = confirmState(strict, participants);

  const add = () => {
    recordingSession.addParticipant(draft);
    setDraft('');
  };

  return (
    <RecordingDialog
      open={open}
      width={520}
      onEscape={onDiscard}
      onOpenAutoFocus={(event) => {
        // Not the first button (Discard): Enter must not throw the take away.
        event.preventDefault();
        (strict && !participants.length ? addField : confirmButton).current?.focus();
      }}
    >
      <DialogPrimitive.Title className="sr-only">Announce the recording</DialogPrimitive.Title>
      <div className="flex items-center gap-[9px] font-mono text-eyebrow uppercase text-signal">
        <BlipDot />
        <span>{strict && held ? 'Held until everyone agrees' : `Recording · ${formatClock(seconds)}`}</span>
        <span className="ml-auto text-ink-muted">{wording.label}</span>
      </div>
      <p lang={wording.language} className="mt-4 font-serif text-announcement text-ink [text-wrap:pretty]">
        {wording.text}
      </p>
      <DialogPrimitive.Description className="mt-2.5 text-[14px] leading-[1.5] text-ink-secondary [text-wrap:pretty]">
        {announcementHint(strict, held)}
      </DialogPrimitive.Description>

      {strict && (
        <>
          {participants.length > 0 && (
            <ul aria-label="Who is in the room" className="mt-[18px] flex flex-wrap gap-2">
              {participants.map((p) => (
                <li
                  key={p.name}
                  className={`flex items-center rounded-full border-[1.5px] ${
                    p.agreed ? 'border-accent bg-accent-soft' : 'border-hairline'
                  }`}
                >
                  <button
                    type="button"
                    aria-pressed={p.agreed}
                    onClick={() => recordingSession.toggleParticipant(p.name)}
                    className={`relative flex items-center gap-2 rounded-full py-2 pl-2.5 pr-2 text-[14px] font-semibold before:absolute before:inset-x-0 before:-inset-y-1 before:content-[''] hover:text-ink ${
                      p.agreed ? 'text-ink' : 'text-ink-secondary'
                    }`}
                  >
                    <span
                      aria-hidden
                      className={`flex h-[17px] w-[17px] shrink-0 items-center justify-center rounded-full border-[1.5px] text-paper ${
                        p.agreed ? 'border-accent bg-accent' : 'border-ink-muted'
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
                    className="relative flex items-center self-stretch rounded-full pl-1 pr-2.5 text-ink-muted before:absolute before:inset-x-0 before:-inset-y-1 before:content-[''] hover:text-ink"
                  >
                    <X aria-hidden className="h-3.5 w-3.5" strokeWidth={2.2} />
                  </button>
                </li>
              ))}
            </ul>
          )}
          <div className="mt-3 flex items-center gap-2">
            <div className={FIELD}>
              <input
                ref={addField}
                type="text"
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') add();
                }}
                enterKeyHint="done"
                aria-label="Add someone"
                placeholder="Add someone"
                className="min-w-0 flex-1 bg-transparent text-[16px] text-ink outline-none placeholder:text-ink-muted"
              />
            </div>
            <button
              type="button"
              aria-label="Add to the list"
              onClick={add}
              className={`flex h-11 w-11 shrink-0 items-center justify-center ${SECONDARY_BUTTON}`}
            >
              <Plus aria-hidden className="h-4 w-4" strokeWidth={2} />
            </button>
          </div>
        </>
      )}

      <div className="mt-[22px] flex justify-end gap-2.5">
        <button type="button" onClick={onDiscard} className={`px-4 py-3 ${SECONDARY_BUTTON}`}>
          Discard
        </button>
        <button
          ref={confirmButton}
          type="button"
          aria-disabled={!confirm.enabled}
          onClick={() => {
            if (confirm.enabled) onConfirm();
          }}
          className={`px-[18px] py-3 text-[14px] ${
            confirm.enabled ? PRIMARY_BUTTON : 'cursor-not-allowed rounded-button bg-hairline font-semibold text-ink-muted'
          }`}
        >
          {confirm.label}
        </button>
      </div>
    </RecordingDialog>
  );
}

/**
 * A call, or another app, took the microphone (the recording is paused), or the
 * battery is low (it carries on). "Kept" is what is safe so far.
 */
export function IosInterruptionCard({
  cause,
  seconds,
  mac,
  deviceName,
  batteryLevel,
  onPrimary,
  onStopAndKeep,
}: {
  /** Null: no card. */
  cause: InterruptionCause | null;
  /** Recorded time kept so far. */
  seconds: number;
  mac: boolean;
  /** "iPhone", "iPad", "Mac": named by the battery warning. */
  deviceName: string;
  batteryLevel: number | null;
  /** Resume now (a call) or Keep recording (the battery). */
  onPrimary: () => void;
  onStopAndKeep: () => void;
}) {
  const primaryButton = useRef<HTMLButtonElement>(null);
  const kept = formatClock(seconds);
  const copy = cause ? interruptionCopy({ cause, mac, deviceName, batteryLevel }) : null;

  return (
    <RecordingDialog
      open={copy !== null}
      width={460}
      onOpenAutoFocus={(event) => {
        // Not the first button (Stop and keep): Enter must not end the recording.
        event.preventDefault();
        primaryButton.current?.focus();
      }}
    >
      {copy && (
        <>
          <div
            className={`flex items-center gap-[9px] font-mono text-eyebrow uppercase ${
              copy.tone === 'signal' ? 'text-signal' : 'text-ink-muted'
            }`}
          >
            <span aria-hidden className="h-2 w-2 shrink-0 rounded-full bg-current" />
            <span>{copy.eyebrow}</span>
            <span className="ml-auto shrink-0 text-ink-muted">Kept · {kept}</span>
          </div>
          <DialogPrimitive.Title className="mt-3.5 text-dialog-title leading-[1.15] text-ink [text-wrap:pretty]">
            {copy.title}
          </DialogPrimitive.Title>
          <DialogPrimitive.Description className="mt-2.5 font-serif text-[17px] leading-[1.5] text-ink-secondary [text-wrap:pretty]">
            {copy.body}
          </DialogPrimitive.Description>
          <div className="mt-[22px] flex flex-wrap justify-end gap-2.5">
            <button type="button" onClick={onStopAndKeep} className={`px-[18px] py-3 text-[14.5px] ${SECONDARY_BUTTON}`}>
              Stop and keep {kept}
            </button>
            <button
              ref={primaryButton}
              type="button"
              onClick={onPrimary}
              className={`px-5 py-[13px] text-[14.5px] ${PRIMARY_BUTTON}`}
            >
              {copy.primary}
            </button>
          </div>
        </>
      )}
    </RecordingDialog>
  );
}

/**
 * Typed notes while recording (prototype "Your notes"): kept apart from the
 * transcript and merged into the outcome, each stamped with its moment. A bottom
 * sheet over 58% of the phone; a 292 px rail beside the recording on iPad and Mac.
 */
export function IosRecordingNotes({
  variant,
  seconds,
  notes,
  onAdd,
  onClose,
}: {
  variant: 'sheet' | 'rail';
  seconds: number;
  notes: TypedNote[];
  onAdd: (text: string) => void;
  /** The sheet covers the controls that opened it, so it brings its own way out. */
  onClose?: () => void;
}) {
  const sheet = variant === 'sheet';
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
    <aside
      aria-label="Your notes"
      className={
        sheet
          ? 'absolute inset-x-0 bottom-0 z-40 flex h-[58%] animate-fade flex-col rounded-t-sheet border-t-[0.5px] border-ink/[0.16] bg-paper/[0.97] shadow-[0_-18px_40px_rgba(32,31,27,0.14)] motion-reduce:animate-none'
          : 'flex w-[292px] shrink-0 animate-fade flex-col border-l-[0.5px] border-ink/[0.12] bg-surface/45 motion-reduce:animate-none'
      }
    >
      <div className="flex items-center justify-between gap-3 px-5 pb-2 pt-[22px]">
        <span className="font-mono text-eyebrow uppercase text-ink-muted">Your notes</span>
        <div className="flex items-center gap-3">
          <span className="font-mono text-eyebrow text-ink-muted">{formatClock(seconds)}</span>
          {onClose && (
            <button type="button" onClick={onClose} className="-my-3 min-h-11 text-[14.5px] font-semibold text-accent">
              Hide notes
            </button>
          )}
        </div>
      </div>
      <div className="flex-1 overflow-auto px-5">
        {notes.map((n, i) => (
          <div key={i} className="flex items-baseline gap-2.5 border-t border-ink/10 py-[11px]">
            <span className="shrink-0 font-mono text-eyebrow text-accent">{formatClock(n.t)}</span>
            <span className="flex-1 text-[14.5px] leading-[1.45] text-ink [text-wrap:pretty]">{n.text}</span>
          </div>
        ))}
        <div className="border-t border-ink/10 py-3.5 font-serif text-[15px] leading-[1.5] text-ink-muted [text-wrap:pretty]">
          Type what matters. Each note is stamped with the time and kept apart from the transcript, then merged into the
          outcome.
        </div>
        <div ref={listEnd} />
      </div>
      <div
        className="flex gap-2 border-t-[0.5px] border-ink/[0.12] px-4 pt-3"
        style={{ paddingBottom: sheet ? 'calc(env(safe-area-inset-bottom) + 14px)' : '16px' }}
      >
        <div className={FIELD}>
          <input
            type="text"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') commit();
            }}
            placeholder={`Note at ${formatClock(seconds)}`}
            aria-label="Note"
            autoFocus={sheet}
            className={`min-w-0 flex-1 bg-transparent text-ink outline-none placeholder:text-ink-muted ${
              sheet ? 'text-[16px]' : 'text-[14px]'
            }`}
          />
        </div>
        <button
          type="button"
          onClick={commit}
          aria-label="Save note"
          className="flex h-11 w-11 shrink-0 items-center justify-center rounded-[11px] bg-ink text-paper transition-colors hover:bg-ink-hover"
        >
          <ArrowRight aria-hidden className="h-3.5 w-3.5" strokeWidth={2.2} />
        </button>
      </div>
    </aside>
  );
}
