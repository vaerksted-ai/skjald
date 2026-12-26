'use client';

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check } from 'lucide-react';
import { format } from 'date-fns';
import { toast } from 'sonner';
import { consentWordingFor } from '@/lib/consentWording';
import { cn } from '@/lib/utils';
import { type CalendarLinkSuggestion, type LineSuggestions, type OutcomeItem, type SessionVoice, type SessionView, sessionService } from '@/services/sessionService';
import { applyChoice } from './lineCorrection';
import {
  doubtPrompt,
  fixedConfirmation,
  linesToFix,
  outcomeWhen,
  pickDoubt,
  shareLabel,
  talkLabel,
  voiceTone,
} from './outcomeView';
import { formatMoment, speakerInitial } from './sessionFormat';
import { SpeakerPicker } from './SpeakerPicker';
import { ME_SPEAKER_ID, nameSuggestions, singleGuest, unplacedInvitees, whichVoice, whichVoiceOf } from './speakerNames';

const NO_ATTENDEES: readonly string[] = [];

/** A section label: pink mono, 10.5 px, 0.12em. */
export const sectionLabel = 'font-mono text-[0.75rem] uppercase tracking-[0.12em] text-pink';

/**
 * Ticked-off actions. The ticks are stored in the core (keyed by the action's text), so Copy and
 * the PDF, Word and email exports carry them and a rewrite keeps a tick on an unchanged item.
 * `overrides` shows a tap at once, before the core has answered.
 */
function useDoneActions(meetingId: string, actions: readonly OutcomeItem[]) {
  const [overrides, setOverrides] = useState<Record<string, boolean>>({});
  useEffect(() => setOverrides({}), [meetingId]);

  // Ticks this device kept before they moved to the core (by position): hand them over once.
  const legacyKey = `skjald.actions-done.${meetingId}`;
  useEffect(() => {
    if (actions.length === 0) return;
    try {
      const raw = localStorage.getItem(legacyKey);
      if (raw === null) return;
      localStorage.removeItem(legacyKey);
      const indexes: unknown = JSON.parse(raw);
      if (!Array.isArray(indexes)) return;
      for (const i of indexes) {
        const id = typeof i === 'number' ? actions[i]?.id : undefined;
        if (id) void sessionService.setTick(meetingId, id, true).catch(() => {});
      }
      setOverrides((prev) => {
        const next = { ...prev };
        for (const i of indexes) {
          const id = typeof i === 'number' ? actions[i]?.id : undefined;
          if (id) next[id] = true;
        }
        return next;
      });
    } catch {
      // Storage unavailable or unreadable: nothing to hand over.
    }
  }, [legacyKey, meetingId, actions]);

  const isDone = (a: OutcomeItem) => (a.id !== undefined && a.id in overrides ? overrides[a.id] : !!a.done);
  const toggle = (a: OutcomeItem) => {
    const id = a.id;
    if (!id) return;
    const next = !isDone(a);
    setOverrides((prev) => ({ ...prev, [id]: next }));
    sessionService.setTick(meetingId, id, next).catch(() => {
      setOverrides((prev) => ({ ...prev, [id]: !next }));
      toast.error('Could not save that tick');
    });
  };
  return { isDone, toggle };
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

/** The name "No" was answered for, kept on this device so the question is not asked again. */
function useDeclinedGuess(meetingId: string) {
  const key = `skjald.speaker-guess-declined.${meetingId}`;
  const [declined, setDeclinedState] = useState<string | null>(null);
  useEffect(() => {
    try {
      setDeclinedState(localStorage.getItem(key));
    } catch {
      setDeclinedState(null);
    }
  }, [key]);
  const setDeclined = (name: string) => {
    setDeclinedState(name);
    try {
      localStorage.setItem(key, name);
    } catch {
      // Storage unavailable: stays dismissed for this visit.
    }
  };
  return [declined, setDeclined] as const;
}

/** The invitees answered "Not now" for the which-voice question, kept on this device so it moves on to the next one. */
function useDeclinedNames(meetingId: string) {
  const key = `skjald.which-voice-declined.${meetingId}`;
  const [declined, setDeclinedState] = useState<string[]>([]);
  useEffect(() => {
    try {
      const raw = JSON.parse(localStorage.getItem(key) ?? '[]');
      setDeclinedState(Array.isArray(raw) ? raw.filter((n): n is string => typeof n === 'string') : []);
    } catch {
      setDeclinedState([]);
    }
  }, [key]);
  const decline = (name: string) => {
    const next = [...declined, name];
    setDeclinedState(next);
    try {
      localStorage.setItem(key, JSON.stringify(next));
    } catch {
      // Storage unavailable: stays dismissed for this visit.
    }
  };
  return [declined, decline] as const;
}

/**
 * "Was this {meeting}?": offered when the recording was not started from a calendar event but its
 * time fits one. Linking brings the invite along (it names the speakers); dismissing is remembered.
 */
function LinkMeetingCard({ meetingId, linked, onLinked }: { meetingId: string; linked: boolean; onLinked: () => void }) {
  const key = `skjald.calendar-link-dismissed.${meetingId}`;
  const [suggestion, setSuggestion] = useState<CalendarLinkSuggestion | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setSuggestion(null);
    if (linked) return;
    try {
      if (localStorage.getItem(key)) return;
    } catch {
      // Storage unavailable: asked again next visit.
    }
    let cancelled = false;
    sessionService
      .suggestCalendarLink(meetingId)
      .then((s) => !cancelled && setSuggestion(s))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [meetingId, linked, key]);

  if (!suggestion) return null;
  const dismiss = () => {
    try {
      localStorage.setItem(key, suggestion.id);
    } catch {
      // Stays dismissed for this visit.
    }
    setSuggestion(null);
  };
  const link = async () => {
    setBusy(true);
    try {
      await sessionService.linkCalendarEvent(meetingId, suggestion);
      setSuggestion(null);
      onLinked();
    } catch (e) {
      toast.error('Could not link the meeting', { description: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(false);
    }
  };
  const when = format(new Date(suggestion.start), 'HH:mm');
  return (
    <div className="glass mt-5 animate-fade rounded-[14px] px-4 py-3">
      <p className="text-[0.875rem] font-semibold leading-[1.35] text-fg">Was this {suggestion.title}?</p>
      <p className="mt-1 text-[0.8125rem] leading-[1.5] text-ink-muted">
        It was on your calendar at {when}. Linking it adds the invite, so I can name the people who spoke.
      </p>
      <div className="mt-2.5 flex flex-wrap gap-1.5">
        <button
          type="button"
          disabled={busy}
          onClick={() => void link()}
          className="press min-h-11 rounded-full bg-sunset-deep px-[22px] text-[0.875rem] font-semibold text-on-sunset disabled:opacity-50"
        >
          Link it
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={dismiss}
          className="press min-h-11 rounded-full border-[0.5px] border-fg/20 px-[22px] text-[0.875rem] font-semibold text-fg disabled:opacity-50"
        >
          Not this
        </button>
      </div>
    </div>
  );
}

function WhoSpoke({
  meetingId,
  attendees,
  speakers,
  duration,
  onChanged,
  reloadKey,
}: {
  meetingId: string;
  /** The other attendees of the calendar event this was recorded for, kept with the meeting. */
  attendees: readonly string[];
  /** The session's speakers, the person recording among them. */
  speakers: readonly { id: string; name: string }[];
  /** The meeting's length in seconds, to say how long each voice spoke. */
  duration: number | null;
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

  // A meeting recorded before the invite was kept: ask the connected calendars for first names.
  const hasInvite = attendees.length > 0;
  useEffect(() => {
    if (hasInvite) {
      setGuesses([]);
      return;
    }
    let cancelled = false;
    sessionService
      .attendeeGuesses(meetingId)
      .then((g) => !cancelled && setGuesses(g))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [meetingId, hasInvite]);

  const offered = hasInvite ? attendees : guesses;
  const [declined, setDeclined] = useDeclinedGuess(meetingId);
  const [declinedNames, declineName] = useDeclinedNames(meetingId);
  const guess = useMemo(() => singleGuest(speakers, voices, attendees), [speakers, voices, attendees]);

  // Two voices and one other person on the invite: that voice is named for them, with a way back.
  // Once per voice (`tried`), and never again for a name the person took away (`declined`).
  const tried = useRef<string | null>(null);
  useEffect(() => {
    if (!guess || declined === guess.name || tried.current === guess.voiceId) return;
    tried.current = guess.voiceId;
    const { voiceId, name } = guess;
    void (async () => {
      try {
        await sessionService.nameVoice(voiceId, name);
        await reload();
        onChanged();
        toast(`Named the other voice ${name}, from the invite`, {
          action: {
            label: 'Not them',
            onClick: () => {
              setDeclined(name);
              sessionService
                .nameVoice(voiceId, '')
                .then(() => reload())
                .then(onChanged)
                .catch(() => {});
            },
          },
        });
      } catch {
        // Left unnamed: the chips still let the person name it.
      }
    })();
  }, [guess, declined]); // eslint-disable-line react-hooks/exhaustive-deps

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

  // No voices stored (diarization has not run, or it found none): the invite still says who was there.
  if (voices.length === 0) {
    if (attendees.length === 0) return null;
    return (
      <>
        <div aria-label="Invited" className="flex flex-wrap gap-1.5">
          {attendees.map((name) => (
            <span key={name} className="glass flex min-h-7 items-center px-3 py-0.5 text-[0.8125rem] font-medium text-fg">
              {name}
            </span>
          ))}
        </div>
      </>
    );
  }
  const unplaced = unplacedInvitees(voices, attendees);
  // Two voices and one invitee ask as before. With more voices or invitees the next invitee is asked about,
  // unless the single-guest rule above has the voice (then "Not them" must not turn into a second question).
  const question = whichVoice(voices, attendees) ?? (guess ? null : whichVoiceOf(voices, attendees, declinedNames));
  return (
    <>
      <div aria-label="Who spoke" className="flex flex-wrap gap-1.5">
        {voices.map((v, i) => {
          const body = (
            <>
              <span
                aria-hidden
                className={cn(
                  'flex h-[1.125rem] w-[1.125rem] shrink-0 items-center justify-center rounded-full text-[0.625rem] font-semibold text-on-sunset',
                  voiceTone(i),
                )}
              >
                {speakerInitial(v.name, v.named)}
              </span>
              {v.name}
              <span className="text-[0.75rem] font-normal text-dim">{shareLabel(v.share)}</span>
            </>
          );
          const style = 'glass relative flex min-h-7 items-center gap-1.5 py-0.5 pl-1.5 pr-3 text-[0.8125rem] font-medium text-fg after:absolute after:-inset-y-[3px] after:inset-x-0 after:content-[\'\']';
          return v.id === ME_SPEAKER_ID ? (
            <span key={v.id} className={style}>
              {body}
            </span>
          ) : (
            <button
              key={v.id}
              type="button"
              onClick={() => setRenaming(v)}
              aria-label={`${v.name}, ${talkLabel(v.share, duration)} of the talk. Rename`}
              className={cn(style, 'press hover:border-cyan')}
            >
              {body}
            </button>
          );
        })}
      </div>
      {question && declined !== question.name && !declinedNames.includes(question.name) && (
        <div className="flex flex-wrap items-center gap-1.5 text-[0.8125rem] text-lede">
          <span>{question.voices.length === 1 ? `Is ${question.voices[0].name} ${question.name}?` : `Which voice is ${question.name}?`}</span>
          {question.voices.map((v) => (
            <button key={v.id} type="button" className="glass press min-h-7 px-3 py-0.5 font-medium text-fg hover:border-cyan" onClick={() => void save(v, question.name)}>
              {question.voices.length === 1 ? 'Yes' : v.name}
            </button>
          ))}
          <button type="button" className="press px-2 text-dim" onClick={() => declineName(question.name)}>
            Not now
          </button>
        </div>
      )}
      {unplaced.length > 0 && (
        <div aria-label="Invited" className="flex flex-wrap items-center gap-1.5 text-[0.75rem] text-dim">
          <span>Invited</span>
          {unplaced.map((name) => (
            <span key={name} className="text-[0.8125rem] text-lede">
              {name}
            </span>
          ))}
        </div>
      )}
      <SpeakerPicker
        meetingId={meetingId}
        voice={renaming}
        meetingVoices={voices}
        attendees={offered}
        onClose={() => setRenaming(null)}
        onChanged={async () => {
          await reload();
          onChanged();
        }}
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
    return <p className="mt-7 animate-fade font-serif text-[0.875rem] italic text-cyan">{fixedConfirmation(fixedWith)}</p>;
  }
  const options = suggestions?.options ?? [];
  if (!doubt || options.length === 0) return null;
  return (
    <div className="glass mt-7 animate-fade rounded-[14px] px-4 py-3">
      <p className="text-[0.8125rem] leading-[1.5] text-ink-muted">{doubtPrompt(doubt)}</p>
      <div className="mt-2.5 flex flex-wrap gap-1.5">
        {options.map((option) => (
          <button
            key={option}
            type="button"
            disabled={busy}
            onClick={() => void fix(option)}
            className="press min-h-11 rounded-full border-[0.5px] border-fg/20 px-3.5 text-[0.875rem] font-semibold text-fg hover:border-cyan hover:text-cyan disabled:opacity-50"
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

/** "21:14": where this was said. Opens the transcript there; nothing when the write-up gave no moment. */
function StampChip({ t, onJumpTo }: { t: number | null; onJumpTo: (t: number) => void }) {
  if (t === null || t < 0) return null;
  const at = formatMoment(t);
  return (
    <button
      type="button"
      onClick={(e) => {
        e.stopPropagation();
        onJumpTo(t);
      }}
      aria-label={`Hear this at ${at}`}
      className="press ml-1.5 inline-flex min-h-5 items-center rounded-md px-1.5 align-baseline font-mono text-[0.75rem] text-dim hover:bg-hover hover:text-cyan"
    >
      {at}
    </button>
  );
}


/**
 * The Outcome tab (design handoff v5): the date line, the title, the lede Skjald wrote in
 * serif, Decided (ruled items), To do (tap to tick), Who spoke (tap to name), and one
 * inline "did you mean" card. `desk` is the iPad/Mac size: a 28 px title (24 px on the
 * phone); the people who spoke sit above it, and Decided and To do stack.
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
  const { isDone: isActionDone, toggle } = useDoneActions(session.id, outcome.actions);
  const consent = extras.consent;
  // A rewrite that is running or failed keeps the earlier outcome (summary service); only
  // show the "nothing yet" states when there is nothing to show.
  const hasContent = !!outcome.summary || outcome.decisions.length > 0 || outcome.actions.length > 0;
  const writing = outcome.status === 'pending';

  const decided = outcome.decisions.length > 0 && (
    <section className="mt-8">
      <h2 className={sectionLabel}>Decided</h2>
      {outcome.decisions.map((d, i) => (
        <div key={i} className="border-t border-rule py-2.5 text-pretty text-[0.875rem] leading-[1.5] text-fg">
          {d.text}
          <StampChip t={d.t} onJumpTo={onJumpTo} />
        </div>
      ))}
    </section>
  );

  const todo = outcome.actions.length > 0 && (
    <section className="mt-8">
      <h2 className={sectionLabel}>To do</h2>
      {outcome.actions.map((a, i) => {
        const isDone = isActionDone(a);
        return (
          <div key={i} className="flex min-h-10 items-start border-t border-rule hover:bg-hover">
            <button
              type="button"
              role="checkbox"
              aria-checked={isDone}
              onClick={() => toggle(a)}
              className="flex min-h-10 flex-1 items-start gap-2.5 py-2.5 text-left"
            >
              <span
                className={cn(
                  'mt-px flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-full border-[1.5px] text-on-sunset transition-colors',
                  isDone ? 'border-pink bg-pink' : 'border-fg/30',
                )}
              >
                {isDone && <Check aria-hidden className="h-[11px] w-[11px]" strokeWidth={3} />}
              </span>
              <span
                className={cn(
                  'flex-1 text-pretty text-[0.875rem] leading-[1.5]',
                  isDone ? 'text-dim line-through' : 'text-fg',
                )}
              >
                {a.text}
              </span>
            </button>
            <span className="flex shrink-0 items-center gap-1 py-2.5 pl-2 text-[0.8125rem] leading-[1.5] text-dim">
              {a.owner && <span>{a.owner}</span>}
              <StampChip t={a.t} onJumpTo={onJumpTo} />
            </span>
          </div>
        );
      })}
    </section>
  );

  return (
    <div className="animate-fade">
      <WhoSpoke
        meetingId={session.id}
        attendees={session.calendarEvent?.attendees ?? NO_ATTENDEES}
        speakers={session.speakers}
        duration={session.duration}
        onChanged={onChanged}
        reloadKey={session}
      />
      <EditableTitle
        title={session.title}
        editing={renaming}
        onEditingChange={onRenamingChange}
        onSave={onRename}
        className={cn(
          'text-pretty font-bold text-fg',
          desk ? 'mt-4 text-[1.75rem] leading-[1.2] tracking-[-0.025em]' : 'mt-3 text-[1.5rem] leading-[1.2] tracking-[-0.02em]',
        )}
      />
      <div className="mt-1.5 font-mono text-[0.75rem] uppercase tracking-[0.1em] text-dim">
        {outcomeWhen(session.startedAt, session.duration)}
      </div>

      <LinkMeetingCard meetingId={session.id} linked={!!session.calendarEvent} onLinked={onChanged} />

      {!hasContent ? (
        <div className="mt-6">
          <p role={writing ? 'status' : undefined} className="font-serif text-[1rem] italic leading-[1.5] text-lede">
            {writing
              ? 'Writing it up…'
              : outcome.status === 'failed'
                ? `I could not write this up${outcome.error ? `: ${outcome.error}` : ''}. The recording and the transcript are kept.`
                : outcome.status === 'completed'
                  ? 'The write-up is saved but I could not read it. Write it up again to retry.'
                  : 'Nothing has been written for this meeting yet.'}
          </p>
          {!writing && (
            <button
              type="button"
              onClick={onWrite}
              className="glass press mt-5 min-h-11 px-[18px] text-[0.875rem] font-semibold text-fg"
            >
              Write it up
            </button>
          )}
        </div>
      ) : (
        <>
          {outcome.status === 'failed' && (
            <p className="mt-4 text-[0.875rem] leading-normal text-dim">
              Writing it up again failed{outcome.error ? `: ${outcome.error}` : ''}. This is the earlier write-up.
            </p>
          )}
          {outcome.sections && outcome.sections.length > 0 ? (
            <div className="mt-6 space-y-6">
              {outcome.sections.map((g, gi) => (
                <section key={gi}>
                  {g.heading && <h2 className="text-[0.875rem] font-semibold leading-[1.4] text-fg">{g.heading}</h2>}
                  <ul className={cn('space-y-1.5', g.heading && 'mt-2')}>
                    {g.items.map((it, ii) => (
                      <li key={ii} className="flex gap-2.5 text-pretty text-[0.875rem] leading-[1.6] text-lede">
                        <span aria-hidden className="mt-[0.68em] h-1 w-1 shrink-0 rounded-full bg-dim" />
                        <span>
                          {it.text}
                          <StampChip t={it.t} onJumpTo={onJumpTo} />
                        </span>
                      </li>
                    ))}
                  </ul>
                </section>
              ))}
            </div>
          ) : outcome.summary && (
            <p
              className="mt-6 whitespace-pre-line text-pretty font-serif text-[1rem] leading-[1.6] text-lede"
            >
              {outcome.summary}
            </p>
          )}
          {decided}
          {todo}
        </>
      )}

      <DoubtCard session={session} onChanged={onChanged} />

      {consent && (
        <p className="mt-8 text-[0.75rem] leading-[1.5] text-dim">
          Consent: announced · {consentWordingFor(consent.region).label || consent.region}.
        </p>
      )}
    </div>
  );
}
