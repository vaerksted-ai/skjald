'use client';

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { Check } from 'lucide-react';
import { toast } from 'sonner';
import { deviceWordNow } from '@/hooks/usePlatform';
import { consentWordingFor } from '@/lib/consentWording';
import { cn } from '@/lib/utils';
import { type LineSuggestions, type SessionVoice, type SessionView, sessionService } from '@/services/sessionService';
import { applyChoice } from './lineCorrection';
import {
  doubtPrompt,
  fixedConfirmation,
  freeGuesses,
  linesToFix,
  outcomeWhen,
  pickDoubt,
  shareLabel,
  voiceTone,
} from './outcomeView';
import { formatMoment, speakerInitial } from './sessionFormat';

/** The one voice that can never be renamed or cleared (`speaker-me` in the database). */
const ME_SPEAKER_ID = 'speaker-me';

/** A section label: pink mono, 10.5 px, 0.12em. */
export const sectionLabel = 'font-mono text-[12px] uppercase tracking-[0.12em] text-pink';

/** Actions ticked off on this device (a per-device convenience). */
function useDoneActions(meetingId: string) {
  const key = `skjald.actions-done.${meetingId}`;
  const [done, setDone] = useState<number[]>([]);
  useEffect(() => {
    try {
      setDone(JSON.parse(localStorage.getItem(key) ?? '[]'));
    } catch {
      setDone([]);
    }
  }, [key]);
  const toggle = (i: number) =>
    setDone((prev) => {
      const next = prev.includes(i) ? prev.filter((x) => x !== i) : [...prev, i];
      try {
        localStorage.setItem(key, JSON.stringify(next));
      } catch {
        // Storage unavailable: still ticks for this visit.
      }
      return next;
    });
  return { done, toggle };
}

function useVoices(meetingId: string) {
  const [voices, setVoices] = useState<SessionVoice[]>([]);
  const reload = useCallback(async () => {
    try {
      setVoices(await sessionService.getVoices(meetingId));
    } catch {
      setVoices([]);
    }
  }, [meetingId]);
  useEffect(() => {
    setVoices([]);
    void reload();
  }, [reload]);
  return { voices, reload };
}

// ---------------------------------------------------------------------------
// Who spoke
// ---------------------------------------------------------------------------

/** Names one voice (or clears its name). A name applies in every meeting the voice is in. */
function RenameVoiceDialog({
  voice,
  guesses,
  onClose,
  onSave,
}: {
  voice: SessionVoice | null;
  guesses: string[];
  onClose: () => void;
  onSave: (voice: SessionVoice, name: string) => Promise<void>;
}) {
  const [draft, setDraft] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    setDraft(voice?.named ? voice.name : '');
    setBusy(false);
  }, [voice]);

  const save = async (name: string) => {
    if (!voice || busy) return;
    setBusy(true);
    await onSave(voice, name.trim());
  };

  return (
    <DialogPrimitive.Root open={voice !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="fixed inset-0 z-[60] animate-fade bg-scrim" />
        <DialogPrimitive.Content
          aria-describedby={undefined}
          className="glass-sheet fixed inset-0 z-[60] m-auto h-fit w-[380px] max-w-[calc(100%-32px)] animate-rise rounded-[22px] p-6 text-fg outline-none motion-reduce:animate-none"
        >
          <DialogPrimitive.Title className="text-[21px] font-bold leading-[1.2] tracking-[-0.025em]">
            Who is this?
          </DialogPrimitive.Title>
          <p className="mt-2 text-[14px] leading-[1.5] text-ink-muted">
            Name a voice once and it is named in every meeting it is in.
          </p>
          <input
            type="text"
            value={draft}
            autoFocus
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.nativeEvent.isComposing && draft.trim()) void save(draft);
            }}
            placeholder="A name"
            aria-label="Name"
            className="mt-4 h-11 w-full rounded-field border-[0.5px] border-fg/20 bg-hover px-3.5 text-[16px] text-fg outline-none placeholder:text-dim focus:border-cyan"
          />
          {guesses.length > 0 && (
            <div className="mt-3 flex flex-wrap gap-1.5">
              {guesses.map((g) => (
                <button
                  key={g}
                  type="button"
                  onClick={() => setDraft(g)}
                  className="press relative min-h-9 rounded-full before:absolute before:-inset-y-1 before:inset-x-0 before:content-[''] border-[0.5px] border-fg/20 px-3 text-[13.5px] font-semibold text-fg hover:border-cyan hover:text-cyan"
                >
                  {g}
                </button>
              ))}
            </div>
          )}
          <div className="mt-5 flex items-center gap-2.5">
            {voice?.named && (
              <button
                type="button"
                onClick={() => void save('')}
                className="min-h-11 px-1 text-[14px] font-semibold text-dim hover:text-fg"
              >
                Clear the name
              </button>
            )}
            <span className="flex-1" />
            <button
              type="button"
              onClick={onClose}
              className="press min-h-11 rounded-full border-[0.5px] border-fg/20 px-[18px] text-[14px] font-semibold text-fg"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={!draft.trim() || busy}
              onClick={() => void save(draft)}
              className="press min-h-11 rounded-full bg-sunset px-[22px] text-[14px] font-semibold text-on-sunset disabled:opacity-40"
            >
              Save
            </button>
          </div>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}

function WhoSpoke({
  meetingId,
  onChanged,
  reloadKey,
}: {
  meetingId: string;
  onChanged: () => void;
  /** Changes when the session was reloaded, so a rename elsewhere shows here. */
  reloadKey: unknown;
}) {
  const { voices, reload } = useVoices(meetingId);
  const [renaming, setRenaming] = useState<SessionVoice | null>(null);
  const [guesses, setGuesses] = useState<string[]>([]);

  useEffect(() => {
    void reload();
  }, [reloadKey, reload]);

  // First names from the calendar invite, offered to a voice with no name yet.
  useEffect(() => {
    let cancelled = false;
    sessionService
      .attendeeGuesses(meetingId)
      .then((g) => !cancelled && setGuesses(g))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [meetingId]);

  const save = async (voice: SessionVoice, name: string) => {
    try {
      await sessionService.nameVoice(voice.id, name);
      setRenaming(null);
      await reload();
      onChanged();
    } catch (e) {
      setRenaming(null);
      toast.error('The name could not be saved', { description: e instanceof Error ? e.message : String(e) });
    }
  };

  if (voices.length === 0) return null;
  return (
    <>
      <h2 className={cn(sectionLabel, 'mt-8')}>Who spoke</h2>
      <div className="mt-3 flex flex-wrap gap-2">
        {voices.map((v, i) => {
          const body = (
            <>
              <span
                aria-hidden
                className={cn(
                  'flex h-[22px] w-[22px] items-center justify-center rounded-full text-[12px] font-semibold text-on-sunset',
                  voiceTone(i),
                )}
              >
                {speakerInitial(v.name, v.named)}
              </span>
              {v.name}
              <span className="font-normal text-dim">{shareLabel(v.share)}</span>
            </>
          );
          const style = 'glass flex min-h-11 items-center gap-2 py-2 pl-2 pr-3.5 text-[14px] font-semibold text-fg';
          return v.id === ME_SPEAKER_ID ? (
            <span key={v.id} className={style}>
              {body}
            </span>
          ) : (
            <button
              key={v.id}
              type="button"
              onClick={() => setRenaming(v)}
              aria-label={`${v.name}, ${shareLabel(v.share)} of the talk. Rename`}
              className={cn(style, 'press hover:border-cyan')}
            >
              {body}
            </button>
          );
        })}
      </div>
      <RenameVoiceDialog
        voice={renaming}
        guesses={freeGuesses(voices, guesses)}
        onClose={() => setRenaming(null)}
        onSave={save}
      />
    </>
  );
}

// ---------------------------------------------------------------------------
// The name I was not sure about
// ---------------------------------------------------------------------------

/**
 * One inline card for the lowest-confidence word in the transcript, with what it may have
 * meant. A choice corrects every line that doubted that word and puts it in Vocabulary;
 * the card is then replaced by one confirming line.
 */
function DoubtCard({ session, onChanged }: { session: SessionView; onChanged: () => void }) {
  const doubt = useMemo(() => pickDoubt(session.lines), [session.lines]);
  const [suggestions, setSuggestions] = useState<LineSuggestions | null>(null);
  const [fixedWith, setFixedWith] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const lineId = doubt?.lineId;

  useEffect(() => {
    setSuggestions(null);
    if (!lineId) return;
    let cancelled = false;
    sessionService
      .lineSuggestions(session.id, lineId)
      .then((s) => !cancelled && setSuggestions(s))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [session.id, lineId]);

  const fix = async (choice: string) => {
    if (!doubt || busy) return;
    setBusy(true);
    try {
      let changed = 0;
      for (const line of linesToFix(session.lines, doubt.word)) {
        const replacing = line.id === doubt.lineId ? [line.uncertainWord, suggestions?.heard ?? null] : [line.uncertainWord];
        const text = applyChoice(line.text, replacing, choice);
        if (text === line.text) continue;
        // `true`: the corrected word goes to Vocabulary, which is what "I will remember it" rests on.
        await sessionService.editLine(session.id, line.id, text, null, true);
        changed++;
      }
      if (changed === 0) {
        toast.error('I could not find that word in the line any more');
        return;
      }
      setFixedWith(choice);
      onChanged();
    } catch (e) {
      toast.error('The correction could not be saved', { description: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(false);
    }
  };

  if (fixedWith) {
    return <p className="mt-7 animate-fade font-serif text-[16px] italic text-cyan">{fixedConfirmation(fixedWith)}</p>;
  }
  const options = suggestions?.options ?? [];
  if (!doubt || options.length === 0) return null;
  return (
    <div className="glass mt-7 animate-fade rounded-[18px] px-[18px] py-4 motion-reduce:animate-none">
      <p className="text-[14px] leading-[1.5] text-ink-muted">{doubtPrompt(doubt)}</p>
      <div className="mt-2.5 flex flex-wrap gap-1.5">
        {options.map((option) => (
          <button
            key={option}
            type="button"
            disabled={busy}
            onClick={() => void fix(option)}
            className="press min-h-11 rounded-full border-[0.5px] border-fg/20 px-3.5 text-[14px] font-semibold text-fg hover:border-cyan hover:text-cyan disabled:opacity-50"
          >
            {option}
          </button>
        ))}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// The outcome
// ---------------------------------------------------------------------------

/**
 * The Outcome tab (design handoff v5): the date line, the title, the lede Skjald wrote in
 * serif, Decided (ruled items), To do (tap to tick), Who spoke (tap to name), and one
 * inline "did you mean" card. `desk` is the iPad/Mac size: a 44 px title, and Decided
 * beside To do.
 */
/** The meeting's title: tap to rename. Enter or leaving the field saves; Escape keeps the old one. */
function EditableTitle({
  title,
  editing,
  onEditingChange,
  onSave,
  className,
}: {
  title: string;
  editing: boolean;
  onEditingChange: (editing: boolean) => void;
  onSave: (title: string) => void;
  className: string;
}) {
  const [draft, setDraft] = useState(title);
  const cancelled = useRef(false);

  useEffect(() => {
    if (editing) {
      cancelled.current = false;
      setDraft(title);
    }
  }, [editing, title]);

  if (!editing) {
    return (
      <h1 className={className}>
        <button
          type="button"
          onClick={() => onEditingChange(true)}
          aria-label={`Rename “${title}”`}
          className="block w-full cursor-text text-left"
        >
          {title}
        </button>
      </h1>
    );
  }

  return (
    <h1 className={className}>
      <textarea
        autoFocus
        rows={1}
        value={draft}
        aria-label="Meeting title"
        maxLength={200}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => setDraft(e.target.value.replace(/\n/g, ' '))}
        onKeyDown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            e.currentTarget.blur();
          } else if (e.key === 'Escape') {
            cancelled.current = true;
            e.currentTarget.blur();
          }
        }}
        onBlur={() => (cancelled.current ? onEditingChange(false) : onSave(draft))}
        className="block w-full resize-none overflow-hidden border-0 bg-transparent p-0 font-[inherit] text-[length:inherit] font-bold leading-[inherit] tracking-[inherit] text-fg outline-none [field-sizing:content]"
      />
    </h1>
  );
}

export function OutcomeTab({
  session,
  desk,
  onJumpTo,
  onWrite,
  onChanged,
  renaming,
  onRenamingChange,
  onRename,
}: {
  session: SessionView;
  desk: boolean;
  onJumpTo: (t: number) => void;
  onWrite: () => void;
  /** A correction or a name changed the session: load it again. */
  onChanged: () => void;
  /** The title is being edited (started here by a tap, or from the menu's Rename). */
  renaming: boolean;
  onRenamingChange: (renaming: boolean) => void;
  onRename: (title: string) => void;
}) {
  const { outcome, extras } = session;
  const { done, toggle } = useDoneActions(session.id);
  const consent = extras.consent;
  // A rewrite that is running or failed keeps the earlier outcome (summary service); only
  // show the "nothing yet" states when there is nothing to show.
  const hasContent = !!outcome.summary || outcome.decisions.length > 0 || outcome.actions.length > 0;
  const writing = outcome.status === 'pending';

  const decided = outcome.decisions.length > 0 && (
    <section className={desk ? undefined : 'mt-9'}>
      <h2 className={sectionLabel}>Decided</h2>
      {outcome.decisions.map((d, i) => (
        <button
          key={i}
          type="button"
          disabled={d.t === null}
          onClick={() => d.t !== null && onJumpTo(d.t)}
          className="flex w-full items-baseline gap-3 border-t border-rule py-3.5 text-left text-[16px] leading-[1.45] text-fg enabled:hover:bg-hover"
        >
          <span className="flex-1 text-pretty">{d.text}</span>
          {d.t !== null && <span className="shrink-0 font-mono text-[12px] text-cyan">{formatMoment(d.t)}</span>}
        </button>
      ))}
    </section>
  );

  const todo = outcome.actions.length > 0 && (
    <section className={desk ? undefined : 'mt-8'}>
      <h2 className={sectionLabel}>To do</h2>
      {outcome.actions.map((a, i) => {
        const isDone = done.includes(i);
        return (
          <button
            key={i}
            type="button"
            role="checkbox"
            aria-checked={isDone}
            onClick={() => toggle(i)}
            className="flex min-h-11 w-full items-start gap-3 border-t border-rule py-3.5 text-left hover:bg-hover"
          >
            <span
              className={cn(
                'mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-full border-[1.5px] text-on-sunset transition-colors',
                isDone ? 'border-pink bg-pink' : 'border-fg/30',
              )}
            >
              {isDone && <Check aria-hidden className="h-[11px] w-[11px]" strokeWidth={3} />}
            </span>
            <span
              className={cn(
                'flex-1 text-pretty text-[16px] leading-[1.45]',
                isDone ? 'text-dim line-through' : 'text-fg',
              )}
            >
              {a.text}
            </span>
          </button>
        );
      })}
    </section>
  );

  return (
    <div className="animate-fade">
      <div className="font-mono text-[12px] uppercase tracking-[0.12em] text-dim">
        {outcomeWhen(session.startedAt, session.duration)}
      </div>
      <EditableTitle
        title={session.title}
        editing={renaming}
        onEditingChange={onRenamingChange}
        onSave={onRename}
        className={cn(
          'text-pretty font-bold text-fg',
          desk ? 'mt-3.5 text-[44px] leading-[1.05] tracking-[-0.04em]' : 'mt-3 text-[32px] leading-[1.1] tracking-[-0.035em]',
        )}
      />

      {!hasContent ? (
        <div className="mt-6">
          <p className={cn('font-serif italic leading-[1.5] text-lede', desk ? 'text-[21px]' : 'text-[19px]')}>
            {writing
              ? 'Writing it up…'
              : outcome.status === 'failed'
                ? `I could not write this up${outcome.error ? `: ${outcome.error}` : ''}. The recording and the transcript are kept.`
                : 'Nothing has been written for this meeting yet.'}
          </p>
          {!writing && (
            <button
              type="button"
              onClick={onWrite}
              className="glass press mt-5 min-h-11 px-[18px] text-[14px] font-semibold text-fg"
            >
              Write it up
            </button>
          )}
        </div>
      ) : (
        <>
          {outcome.status === 'failed' && (
            <p className="mt-4 text-[14px] leading-normal text-dim">
              Writing it up again failed{outcome.error ? `: ${outcome.error}` : ''}. This is the earlier write-up.
            </p>
          )}
          {outcome.summary && (
            <p
              className={cn(
                'mt-6 whitespace-pre-line text-pretty font-serif leading-[1.5] text-lede',
                desk ? 'text-[21px]' : 'text-[19px]',
              )}
            >
              {outcome.summary}
            </p>
          )}
          {desk ? (
            (decided || todo) && <div className="mt-11 grid grid-cols-2 items-start gap-10">{decided}{todo}</div>
          ) : (
            <>
              {decided}
              {todo}
            </>
          )}
        </>
      )}

      <WhoSpoke meetingId={session.id} onChanged={onChanged} reloadKey={session} />
      <DoubtCard session={session} onChanged={onChanged} />

      {hasContent && (
        <p className="mt-9 text-[13px] leading-[1.5] text-dim">
          Written by a model on this {deviceWordNow()} from {session.lines.length}{' '}
          {session.lines.length === 1 ? 'line' : 'lines'}. The transcript is what was said; this is a reading of it.
          {consent && ` Consent: announced · ${consentWordingFor(consent.region).label || consent.region}.`}
        </p>
      )}
    </div>
  );
}
