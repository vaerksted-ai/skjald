'use client';

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { format } from 'date-fns';
import { toast } from 'sonner';
import { consentWordingFor } from '@/lib/consentWording';
import { cn } from '@/lib/utils';
import { type CalendarLinkSuggestion, type LineSuggestions, type SessionVoice, type SessionView, sessionService } from '@/services/sessionService';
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
import { ME_SPEAKER_ID, nameSuggestions, singleGuest, unplacedInvitees, whichVoice } from './speakerNames';

const NO_ATTENDEES: readonly string[] = [];

/** A section label: pink mono, 10.5 px, 0.12em. */
export const sectionLabel = 'font-mono text-[0.75rem] uppercase tracking-[0.12em] text-pink';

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

/**
 * "We were 3": how many people were in the meeting, said once, and the voices are looked at again with that number
 * (an invite or the general cap decides when nobody says). Shown only when there are three or more voices to
 * question; with fewer there is nothing to fix. The answer is kept for the meeting.
 */
function SpeakerCount({
  meetingId,
  voices,
  invited,
  onChanged,
}: {
  meetingId: string;
  voices: SessionVoice[];
  /** How many other people the invite lists; the voices are looked for as these plus the person unless they say otherwise. */
  invited: number;
  onChanged: () => void;
}) {
  const [working, setWorking] = useState(false);
  useEffect(() => {
    if (!working) return;
    const done = listen<{ meetingId?: string; meeting_id?: string }>('diarization-complete', (e) => {
      if ((e.payload.meetingId ?? e.payload.meeting_id) === meetingId) {
        setWorking(false);
        onChanged();
      }
    });
    const failed = listen<{ meetingId?: string; meeting_id?: string }>('diarization-error', (e) => {
      if ((e.payload.meetingId ?? e.payload.meeting_id) === meetingId) {
        setWorking(false);
        toast.error('The voices could not be looked at again');
      }
    });
    return () => {
      done.then((fn) => fn());
      failed.then((fn) => fn());
    };
  }, [working, meetingId, onChanged]);
  if (voices.length < 3) return null;
  const choose = async (count: number) => {
    setWorking(true);
    try {
      await invoke('api_set_expected_speakers', { meetingId, count });
    } catch (e) {
      setWorking(false);
      toast.error('Could not look at the voices again', { description: e instanceof Error ? e.message : String(e) });
    }
  };
  return (
    <div aria-label="How many people were there" className="flex flex-wrap items-center gap-1.5 text-[0.8125rem] text-lede">
      <span>{working ? 'Looking at the voices again…' : `${voices.length} voices found.${invited > 0 ? ` The invite lists ${invited + 1} people, you included.` : ''} How many of you were there?`}</span>
      {!working &&
        [2, 3, 4, 5, 6].map((n) => (
          <button key={n} type="button" className="glass press min-h-7 min-w-7 px-2.5 py-0.5 font-medium text-fg hover:border-cyan" onClick={() => void choose(n)}>
            {n}
          </button>
        ))}
    </div>
  );
}

/** A meeting with no voices (the service sent none, or listening found none): "Find the speakers" listens to the recording on this device. */
function FindSpeakers({ meetingId, invited, onChanged }: { meetingId: string; invited: number; onChanged: () => void }) {
  const [working, setWorking] = useState(false);
  useEffect(() => {
    if (!working) return;
    const done = listen<{ meetingId?: string; meeting_id?: string }>('diarization-complete', (e) => {
      if ((e.payload.meetingId ?? e.payload.meeting_id) === meetingId) {
        setWorking(false);
        onChanged();
      }
    });
    const failed = listen<{ meetingId?: string; meeting_id?: string }>('diarization-error', (e) => {
      if ((e.payload.meetingId ?? e.payload.meeting_id) === meetingId) {
        setWorking(false);
        toast.error('The speakers could not be found');
      }
    });
    return () => {
      done.then((fn) => fn());
      failed.then((fn) => fn());
    };
  }, [working, meetingId, onChanged]);
  const go = async () => {
    setWorking(true);
    try {
      await sessionService.findSpeakers(meetingId);
    } catch (e) {
      setWorking(false);
      toast.error('Could not look for the speakers', { description: e instanceof Error ? e.message : String(e) });
    }
  };
  return (
    <div aria-label="No speakers yet" className="flex flex-wrap items-center gap-1.5 text-[0.8125rem] text-lede">
      <span>{working ? 'Listening for who spoke… this can take a few minutes.' : `No speakers found yet.${invited > 0 ? ` The invite lists ${invited + 1} people, you included.` : ''}`}</span>
      {!working && (
        <button type="button" className="glass press min-h-7 px-3 py-0.5 font-medium text-fg hover:border-cyan" onClick={() => void go()}>
          Find the speakers
        </button>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Who spoke
// ---------------------------------------------------------------------------

/**
 * "Which voice is you?": offered when none of the voices is the person's own "Me" (a room meeting, a phone call, Cloud:
 * the microphone heard everyone and the voice print did not match by itself). One tap moves that voice's lines to "Me"
 * and teaches the voice print from this meeting. "Not now" is remembered on this device.
 */
function WhichIsMe({ meetingId, voices, onChanged }: { meetingId: string; voices: SessionVoice[]; onChanged: () => void }) {
  const key = `skjald.me-guess-declined.${meetingId}`;
  const [hidden, setHidden] = useState(false);
  const [hasMe, setHasMe] = useState<boolean | null>(null);
  useEffect(() => {
    try {
      setHidden(localStorage.getItem(key) === '1');
    } catch {
      setHidden(false);
    }
  }, [key]);
  // "Me" is never in the voice list, so ask whether a line already is the person's own.
  useEffect(() => {
    let cancelled = false;
    sessionService
      .meetingHasMe(meetingId)
      .then((has) => !cancelled && setHasMe(has))
      .catch(() => !cancelled && setHasMe(true));
    return () => {
      cancelled = true;
    };
  }, [meetingId, voices]);
  if (hidden || hasMe !== false || voices.length < 2) return null;
  const choose = async (voice: SessionVoice) => {
    try {
      await sessionService.claimVoiceAsMe(meetingId, voice.id);
      onChanged();
    } catch (e) {
      toast.error('Could not set this voice as you', { description: e instanceof Error ? e.message : String(e) });
    }
  };
  const dismiss = () => {
    setHidden(true);
    try {
      localStorage.setItem(key, '1');
    } catch {
      // Storage unavailable: hidden for this visit.
    }
  };
  return (
    <div className="flex flex-wrap items-center gap-1.5 text-[0.8125rem] text-lede">
      <span>Which voice is you?</span>
      {voices
        .filter((v) => !v.named)
        .map((v) => (
          <button key={v.id} type="button" className="glass press min-h-7 px-3 py-0.5 font-medium text-fg hover:border-cyan" onClick={() => void choose(v)}>
            {v.name}
          </button>
        ))}
      <button type="button" className="press px-2 text-dim" onClick={dismiss}>
        Not now
      </button>
    </div>
  );
}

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
          className="press min-h-11 rounded-full bg-sunset px-[22px] text-[0.875rem] font-semibold text-on-sunset disabled:opacity-50"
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
    return (
      <>
        <FindSpeakers meetingId={meetingId} invited={attendees.length} onChanged={() => { void reload(); onChanged(); }} />
        {attendees.length > 0 && (
          <div aria-label="Invited" className="mt-1.5 flex flex-wrap gap-1.5">
            {attendees.map((name) => (
              <span key={name} className="glass flex min-h-7 items-center px-3 py-0.5 text-[0.8125rem] font-medium text-fg">
                {name}
              </span>
            ))}
          </div>
        )}
      </>
    );
  }
  const unplaced = unplacedInvitees(voices, attendees);
  const question = whichVoice(voices, attendees);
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
      <SpeakerCount meetingId={meetingId} voices={voices} invited={attendees.length} onChanged={() => { void reload(); onChanged(); }} />
      <WhichIsMe meetingId={meetingId} voices={voices} onChanged={() => { void reload(); onChanged(); }} />
      {question && declined !== question.name && (
        <div className="flex flex-wrap items-center gap-1.5 text-[0.8125rem] text-lede">
          <span>Which voice is {question.name}?</span>
          {question.voices.map((v) => (
            <button key={v.id} type="button" className="glass press min-h-7 px-3 py-0.5 font-medium text-fg hover:border-cyan" onClick={() => void save(v, question.name)}>
              {v.name}
            </button>
          ))}
          <button type="button" className="press px-2 text-dim" onClick={() => setDeclined(question.name)}>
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
  const { done, toggle } = useDoneActions(session.id);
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
        const isDone = done.includes(i);
        return (
          <div key={i} className="flex min-h-10 items-start border-t border-rule hover:bg-hover">
            <button
              type="button"
              role="checkbox"
              aria-checked={isDone}
              onClick={() => toggle(i)}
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
