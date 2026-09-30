'use client';

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ArrowRight, Lock, X } from 'lucide-react';
import { toast } from 'sonner';
import { languageName } from '@/components/TranscriptionLanguageSelector';
import { deviceKindNow, deviceWordNow } from '@/hooks/usePlatform';
import type { TypedNote } from '@/lib/recordingSession';
import {
  type RetentionSchedule,
  type SessionVoice,
  type SessionView,
  sessionService,
} from '@/services/sessionService';
import {
  assignGuesses,
  describeMarkers,
  formatMoment,
  speakerAction,
  speakerInitial,
  speakerMeta,
  speakersSummary,
  whereItLives,
} from './sessionFormat';

/** The one voice that can never be renamed or cleared (`speaker-me` in the database). */
const ME_SPEAKER_ID = 'speaker-me';

export interface SessionDetails {
  status: 'loading' | 'ready' | 'error';
  error: string | null;
  /** Readable names of the languages heard. */
  languages: string[];
  voices: SessionVoice[];
  /** Calendar first names offered to unnamed voices, by voice id. */
  suggestions: Record<string, string>;
  notes: TypedNote[];
  markers: { t: number; text: string }[];
  /** The "Where it lives" sentence, from the real retention setting and tag rule. */
  where: string;
  /** Spread into `<SessionFacts />`. */
  facts: { languages: string[]; speakersNamed: number; speakersTotal: number; notes: number; markers: number };
  /** Resolves true once the note is saved; a failure is toasted. */
  addNote: (text: string) => Promise<boolean>;
  /** An empty name clears the voice. Applies in every session it appears in. */
  nameVoice: (voice: SessionVoice, name: string) => Promise<boolean>;
  /** Loads again, e.g. after the tag changed or speakers were separated again. */
  reload: () => Promise<void>;
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/**
 * Everything the facts line and the Details panel show about one session,
 * loaded through the session commands. Mount it once per session screen and
 * share the result between `<SessionFacts />` and `<SessionDetailsCards />`.
 */
export function useSessionDetails(meetingId: string | null): SessionDetails {
  const [session, setSession] = useState<SessionView | null>(null);
  const [voices, setVoices] = useState<SessionVoice[]>([]);
  const [guesses, setGuesses] = useState<string[]>([]);
  const [retention, setRetention] = useState<RetentionSchedule | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Ignores a load that a newer one, another session or an unmount has overtaken.
  const request = useRef(0);

  const load = useCallback(async () => {
    const mine = ++request.current;
    if (!meetingId) {
      setSession(null);
      setError(null);
      return;
    }
    const [sessionResult, voicesResult, retentionResult] = await Promise.allSettled([
      sessionService.getSession(meetingId),
      sessionService.getVoices(meetingId),
      sessionService.getRetention(),
    ]);
    if (mine !== request.current) return;
    if (sessionResult.status === 'rejected') {
      setSession(null);
      setError(message(sessionResult.reason));
      return;
    }
    setError(null);
    setSession(sessionResult.value);
    setVoices(voicesResult.status === 'fulfilled' ? voicesResult.value : []);
    setRetention(retentionResult.status === 'fulfilled' ? retentionResult.value : null);
    // The calendar can be slow; the panel does not wait for it.
    const guessed = await sessionService.attendeeGuesses(meetingId).catch(() => []);
    if (mine === request.current) setGuesses(guessed);
  }, [meetingId]);

  useEffect(() => {
    setSession(null);
    setVoices([]);
    setGuesses([]);
    load();
    return () => {
      request.current++;
    };
  }, [load]);

  const addNote = useCallback(
    async (text: string) => {
      if (!meetingId || !text.trim()) return false;
      try {
        const note = await sessionService.addNote(meetingId, text.trim());
        setSession((prev) => prev && { ...prev, extras: { ...prev.extras, notes: [...prev.extras.notes, note] } });
        return true;
      } catch (e) {
        toast.error(message(e));
        return false;
      }
    },
    [meetingId],
  );

  const nameVoice = useCallback(
    async (voice: SessionVoice, name: string) => {
      if (!meetingId || voice.id === ME_SPEAKER_ID) return false;
      try {
        await sessionService.nameVoice(voice.id, name);
        setVoices(await sessionService.getVoices(meetingId));
        return true;
      } catch (e) {
        toast.error(message(e));
        return false;
      }
    },
    [meetingId],
  );

  return useMemo<SessionDetails>(() => {
    const languages = (session?.languages ?? []).map(languageName);
    const notes = session?.extras.notes ?? [];
    const markers = session ? describeMarkers(session.extras.markers, session.lines) : [];
    return {
      status: error ? 'error' : session ? 'ready' : 'loading',
      error,
      languages,
      voices,
      suggestions: assignGuesses(voices, guesses),
      notes,
      markers,
      where: session
        ? whereItLives({
            retention,
            audioBytes: session.audioBytes,
            hasAudio: session.audioPath !== null,
            tag: session.tag,
            ruleDestination: session.ruleDestination,
            onPhone: deviceKindNow() === 'iphone',
          })
        : '',
      facts: {
        languages,
        speakersNamed: voices.filter((v) => v.named).length,
        speakersTotal: voices.length,
        notes: notes.length,
        markers: markers.length,
      },
      addNote,
      nameVoice,
      reload: load,
    };
  }, [session, voices, guesses, retention, error, addNote, nameVoice, load]);
}

/** "Details" and its close button (a 44 px hit area around the 32 px look). */
export function SessionDetailsHeader({ onClose }: { onClose: () => void }) {
  return (
    <div className="flex items-center justify-between px-0.5 pt-0.5">
      <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-ink">Details</h2>
      <button
        type="button"
        onClick={onClose}
        aria-label="Close details"
        className="press relative flex h-8 w-8 items-center justify-center rounded-[9px] text-ink-secondary after:absolute after:-inset-1.5 after:content-[''] hover:bg-surface/90 hover:text-ink"
      >
        <X aria-hidden className="h-3.5 w-3.5" strokeWidth={2.2} />
      </button>
    </div>
  );
}

const eyebrow = 'font-mono text-eyebrow uppercase text-ink-muted';

function Card({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="rounded-card border-[0.5px] border-ink/[0.14] bg-surface/[0.64] p-4 shadow-[inset_0_1px_0_rgba(255,255,255,0.8)]">
      <h3 className={eyebrow}>{title}</h3>
      {children}
    </section>
  );
}

/** A text field with a round submit arrow at its end; Enter submits too. */
function FieldWithSubmit({
  placeholder,
  submitLabel,
  autoFocus,
  onSubmit,
}: {
  placeholder: string;
  submitLabel: string;
  autoFocus?: boolean;
  /** Resolves true when the value was taken, which clears the field. */
  onSubmit: (value: string) => Promise<boolean>;
}) {
  const [draft, setDraft] = useState('');
  const commit = async () => {
    if (draft.trim() && (await onSubmit(draft))) setDraft('');
  };
  return (
    <div className="mt-2.5 flex h-9 items-center gap-2 rounded-icon border-[0.5px] border-ink/[0.16] bg-lift/70 px-[11px]">
      <input
        type="text"
        value={draft}
        autoFocus={autoFocus}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') commit();
        }}
        placeholder={placeholder}
        aria-label={placeholder}
        className="min-w-0 flex-1 bg-transparent text-[13.5px] text-ink outline-none placeholder:text-ink-muted"
      />
      <button
        type="button"
        onClick={commit}
        aria-label={submitLabel}
        className="press relative flex h-5 w-5 shrink-0 items-center justify-center rounded-md bg-ink text-paper after:absolute after:-inset-3 after:content-['']"
      >
        <ArrowRight aria-hidden className="h-[11px] w-[11px]" strokeWidth={2.4} />
      </button>
    </div>
  );
}

const row = 'flex w-full items-baseline gap-2.5 border-t border-ink/10 py-[9px] text-left';

/**
 * The five Details cards, in the prototype's order. Presentational: the panel
 * (iPad/Mac) or the sheet (iPhone) around them is the screen's.
 * `onJumpTo` makes a marker open the transcript at its moment.
 */
export function SessionDetailsCards({
  details,
  onJumpTo,
}: {
  details: SessionDetails;
  onJumpTo?: (t: number) => void;
}) {
  const [naming, setNaming] = useState<string | null>(null);
  const device = deviceWordNow();

  if (details.status === 'error') {
    return <p className="px-0.5 text-[13.5px] leading-[1.45] text-ink-secondary">{details.error}</p>;
  }
  if (details.status === 'loading') {
    return (
      <div className="flex items-center gap-2.5 px-0.5 text-[13.5px] text-ink-secondary" role="status">
        <span
          aria-hidden
          className="h-3.5 w-3.5 shrink-0 animate-spinner rounded-full border-[2.2px] border-accent border-r-transparent"
        />
        Loading
      </div>
    );
  }

  const speakerRows = details.voices.map((voice, i) => {
    const locked = voice.id === ME_SPEAKER_ID;
    const suggestion = details.suggestions[voice.id];
    const disc = (
      <span
        aria-hidden
        className={`flex h-[30px] w-[30px] shrink-0 items-center justify-center rounded-full border-[1.5px] font-mono text-[11px] ${
          voice.named ? 'border-ink bg-ink text-paper' : 'border-hairline text-ink-muted'
        }`}
      >
        {speakerInitial(voice.name, voice.named)}
      </span>
    );
    const text = (
      <span className="min-w-0 flex-1">
        <span className={`block text-[13.5px] font-semibold ${voice.named ? 'text-ink' : 'text-ink-secondary'}`}>
          {voice.name}
        </span>
        <span className="mt-0.5 block font-mono text-[10px] uppercase tracking-[0.04em] text-ink-muted">
          {speakerMeta(voice.share, voice.lines, i === 0)}
        </span>
      </span>
    );
    if (locked) {
      return (
        <div key={voice.id} className="flex min-h-[44px] items-center gap-2.5 border-t border-ink/10 py-[7px]">
          {disc}
          {text}
        </div>
      );
    }
    return (
      <div key={voice.id} className="border-t border-ink/10">
        <button
          type="button"
          onClick={() => {
            if (voice.named) details.nameVoice(voice, '');
            else if (suggestion) details.nameVoice(voice, suggestion);
            else setNaming(naming === voice.id ? null : voice.id);
          }}
          className="flex min-h-[44px] w-full items-center gap-2.5 py-[7px] text-left hover:bg-lift/50"
        >
          {disc}
          {text}
          <span className="shrink-0 text-[12.5px] font-semibold text-accent">
            {speakerAction(voice.named, suggestion)}
          </span>
        </button>
        {naming === voice.id && (
          <div className="pb-2.5">
            <FieldWithSubmit
              placeholder="Name"
              submitLabel="Save name"
              autoFocus
              onSubmit={async (name) => {
                const ok = await details.nameVoice(voice, name.trim());
                if (ok) setNaming(null);
                return ok;
              }}
            />
          </div>
        )}
      </div>
    );
  });

  return (
    <>
      {details.languages.length > 0 && (
        <Card title="Languages heard">
          <div className="mt-2.5 flex flex-wrap gap-1.5">
            {details.languages.map((name) => (
              <span key={name} className="rounded-full bg-ink px-[11px] py-[5px] text-[13px] font-semibold text-paper">
                {name}
              </span>
            ))}
          </div>
        </Card>
      )}

      {details.voices.length > 0 && (
        <Card title="Speakers">
          <p className="mt-1.5 text-[12.5px] leading-[1.45] text-ink-secondary">
            {speakersSummary(details.facts.speakersNamed, details.facts.speakersTotal, device)}
          </p>
          <div className="mt-1.5 flex flex-col">{speakerRows}</div>
        </Card>
      )}

      <Card title="Your notes">
        <div className="mt-1.5 flex flex-col">
          {details.notes.map((note, i) => (
            <div key={i} className={row}>
              {note.t >= 0 && (
                <span className="shrink-0 font-mono text-[10.5px] text-accent">{formatMoment(note.t)}</span>
              )}
              <span className="flex-1 text-[13.5px] leading-[1.4] text-ink">{note.text}</span>
            </div>
          ))}
        </div>
        <FieldWithSubmit placeholder="Add a note" submitLabel="Save note" onSubmit={details.addNote} />
      </Card>

      {details.markers.length > 0 && (
        <Card title="Your markers">
          <div className="mt-1.5 flex flex-col">
            {details.markers.map((marker, i) => (
              <button
                key={i}
                type="button"
                disabled={!onJumpTo}
                onClick={() => onJumpTo?.(marker.t)}
                className={`${row} min-h-[44px] enabled:hover:bg-lift/50`}
              >
                <span className="shrink-0 font-mono text-[10.5px] text-ink-muted">{formatMoment(marker.t)}</span>
                <span className="line-clamp-2 text-[13.5px] leading-[1.35] text-ink">{marker.text}</span>
              </button>
            ))}
          </div>
        </Card>
      )}

      <Card title="Where it lives">
        <div className="mt-2.5 flex items-center gap-[9px] text-[13.5px] text-ink">
          <Lock aria-hidden className="h-3.5 w-3.5 text-accent" strokeWidth={2} />
          <span>This {device} only</span>
        </div>
        <p className="mt-2 text-[12.5px] leading-[1.45] text-ink-secondary">{details.where}</p>
      </Card>
    </>
  );
}
