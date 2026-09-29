'use client';

import React, { useCallback, useEffect, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { IosSheet } from '../IosSheet';
import { Eyebrow, TextField } from '../iosUi';

interface Voice {
  id: string;
  name: string;
  named: boolean;
  lines: number;
  share: number;
  sessions: number;
}

interface AttendeeSuggestions {
  attendees: { name: string; email: string }[];
}

const WORDS = ['No', 'One', 'Two', 'Three', 'Four', 'Five', 'Six', 'Seven', 'Eight', 'Nine', 'Ten'];

/** Calendar attendees of this session not already used as a name, for "Name Mette". */
async function attendeeGuesses(meetingId: string, taken: string[]): Promise<string[]> {
  const settled = await Promise.allSettled([
    invoke<AttendeeSuggestions | null>('api_get_calendar_attendee_suggestions', { meetingId }),
    invoke<AttendeeSuggestions | null>('api_get_microsoft_calendar_attendee_suggestions', { meetingId }),
  ]);
  const names = settled
    .flatMap((r) => (r.status === 'fulfilled' && r.value ? r.value.attendees : []))
    .map((a) => (a.name || a.email.split('@')[0]).split(' ')[0])
    .filter(Boolean);
  const lower = taken.map((t) => t.toLowerCase());
  return Array.from(new Set(names)).filter((n) => !lower.includes(n.toLowerCase()));
}

/**
 * Speakers (design prototype): bulk naming. With a session id, that session's
 * voices by talk time, with guesses from the calendar invite; without, every
 * voice across sessions. A name applies in every session the voice is in.
 */
export function IosSpeakersScreen({ meetingId, hideDone = false }: { meetingId: string | null; hideDone?: boolean }) {
  const router = useRouter();
  const [voices, setVoices] = useState<Voice[]>([]);
  const [guesses, setGuesses] = useState<string[]>([]);
  const [naming, setNaming] = useState<Voice | null>(null);
  const [draft, setDraft] = useState('');

  const load = useCallback(async () => {
    try {
      const list = meetingId
        ? await invoke<Voice[]>('api_get_session_voices', { meetingId })
        : await invoke<Voice[]>('api_list_voices');
      setVoices(list);
      if (meetingId)
        setGuesses(
          await attendeeGuesses(
            meetingId,
            list.filter((v) => v.named).map((v) => v.name),
          ),
        );
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
  }, [meetingId]);

  useEffect(() => {
    load();
  }, [load]);

  const setName = async (voice: Voice, name: string) => {
    try {
      await invoke('api_name_voice', { speakerId: voice.id, name });
      setNaming(null);
      load();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
  };

  const named = voices.filter((v) => v.named).length;
  // Guesses go to unnamed voices in talk-time order.
  const unnamed = voices.filter((v) => !v.named);
  const guessFor = (v: Voice) => guesses[unnamed.indexOf(v)];

  return (
    <div className="px-5 pb-16 pt-6">
      <p className="font-serif text-[17px] leading-normal text-ink-secondary">
        {WORDS[voices.length] ?? voices.length} {voices.length === 1 ? 'voice was' : 'voices were'} separated on this
        device. Name one and it is named in every session it appears in.
      </p>
      <Eyebrow className="pb-0.5 pt-6">
        {named} of {voices.length} named · separated on device
      </Eyebrow>
      {voices.map((v, i) => {
        const guess = !v.named ? guessFor(v) : undefined;
        const meta = meetingId
          ? `${Math.round(v.share * 100)}%${i === 0 ? ' of talk time' : ''} · ${v.lines} ${v.lines === 1 ? 'line' : 'lines'}`
          : `${v.sessions} ${v.sessions === 1 ? 'session' : 'sessions'} · ${v.lines} ${v.lines === 1 ? 'line' : 'lines'}`;
        return (
          <button
            key={v.id}
            type="button"
            onClick={() => {
              if (v.named) setName(v, '');
              else if (guess) setName(v, guess);
              else {
                setDraft('');
                setNaming(v);
              }
            }}
            className="flex w-full items-center gap-[13px] border-t border-hairline py-4 text-left active:bg-surface-raised"
          >
            <span
              aria-hidden
              className={`flex h-[34px] w-[34px] shrink-0 items-center justify-center rounded-full border-[1.5px] font-mono text-[12.5px] ${
                v.named ? 'border-ink bg-ink text-surface' : 'border-hairline text-ink-muted'
              }`}
            >
              {v.named ? v.name[0]?.toUpperCase() : v.name.replace(/^Speaker\s*/, '').slice(0, 2)}
            </span>
            <span className="min-w-0 flex-1">
              <span className={`block text-[16px] font-semibold ${v.named ? 'text-ink' : 'text-ink-secondary'}`}>
                {v.name}
              </span>
              <span className="mt-1 block font-mono text-meta uppercase tracking-[0.06em] text-ink-muted">{meta}</span>
            </span>
            <span className="shrink-0 text-[14px] font-semibold text-accent">
              {v.named ? 'Clear' : guess ? `Name ${guess}` : 'Name…'}
            </span>
          </button>
        );
      })}
      <p className="mt-0.5 border-t border-hairline pt-[22px] text-[14.5px] leading-normal text-ink-secondary">
        Voice prints stay in the app&apos;s own store and are never part of an export unless you ask for them.
      </p>
      {!hideDone && (
        <button
          type="button"
          onClick={() => router.back()}
          className="mt-6 w-full rounded-field bg-ink p-[17px] text-[16px] font-semibold text-surface active:opacity-90"
        >
          Done
        </button>
      )}

      <IosSheet open={naming !== null} onClose={() => setNaming(null)} label="Name this voice">
        <h2 className="text-[21px] font-bold tracking-[-0.025em] text-ink">Name {naming?.name}</h2>
        <div className="mt-4">
          <TextField
            label="Name"
            value={draft}
            onChange={setDraft}
            placeholder="Name"
            autoFocus
            onEnter={() => naming && draft.trim() && setName(naming, draft)}
          />
        </div>
        <button
          type="button"
          disabled={!draft.trim()}
          onClick={() => naming && setName(naming, draft)}
          className="mt-4 w-full rounded-field bg-ink p-4 text-[15.5px] font-semibold text-surface disabled:opacity-40"
        >
          Save
        </button>
      </IosSheet>
    </div>
  );
}
