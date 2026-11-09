'use client';

import React, { useCallback, useEffect, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import type { SessionVoice } from '@/services/sessionService';
import { RowButton, SettingsCard, SettingsRow } from '@/components/settings/rows';
import { SettingsDialog } from '@/components/settings/rows/SettingsDialog';
import { TextField } from '../iosUi';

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

function countOf(n: number, singular: string, plural: string): string {
  return `${n} ${n === 1 ? singular : plural}`;
}

/**
 * Speakers: bulk naming, as a Settings card of one row per voice. With a session id, that
 * session's voices by talk time, with guesses from the calendar invite; without, every voice
 * across sessions (Settings > Transcription). A name applies in every session the voice is in.
 *
 * `hideDone` is the embedded use, inside Settings: cards only. Standalone (the session's
 * speakers link, /speakers) it draws its own padding and a Done button.
 */
export function IosSpeakersScreen({ meetingId, hideDone = false }: { meetingId: string | null; hideDone?: boolean }) {
  const router = useRouter();
  const [voices, setVoices] = useState<SessionVoice[]>([]);
  const [guesses, setGuesses] = useState<string[]>([]);
  const [naming, setNaming] = useState<SessionVoice | null>(null);
  const [draft, setDraft] = useState('');

  const load = useCallback(async () => {
    try {
      const list = meetingId
        ? await invoke<SessionVoice[]>('api_get_session_voices', { meetingId })
        : await invoke<SessionVoice[]>('api_list_voices');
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

  const setName = async (voice: SessionVoice, name: string) => {
    try {
      await invoke('api_name_voice', { speakerId: voice.id, name });
      setNaming(null);
      load();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
  };

  // Guesses go to unnamed voices in talk-time order.
  const unnamed = voices.filter((v) => !v.named);
  const guessFor = (v: SessionVoice) => guesses[unnamed.indexOf(v)];

  const description = meetingId
    ? `${WORDS[voices.length] ?? voices.length} ${voices.length === 1 ? 'voice was' : 'voices were'} separated on this device. Name one and it is named in every session it appears in.`
    : 'Name a voice once and it is named in every session.';

  const body = (
    <>
      <SettingsCard title="Speakers" description={description} className="mb-3">
        {voices.length === 0 && (
          <SettingsRow description="No voices yet. They appear here once a recording has been separated." />
        )}
        {voices.map((v, i) => {
          const guess = !v.named ? guessFor(v) : undefined;
          const meta = meetingId
            ? `${Math.round(v.share * 100)}%${i === 0 ? ' of talk time' : ''} · ${countOf(v.lines, 'line', 'lines')}`
            : `${countOf(v.sessions, 'session', 'sessions')} · ${countOf(v.lines, 'line', 'lines')}`;
          return (
            <SettingsRow
              key={v.id}
              title={<span className={v.named ? undefined : 'text-ink-secondary'}>{v.name}</span>}
              description={meta}
              control={
                <RowButton
                  onClick={() => {
                    if (v.named) setName(v, '');
                    else if (guess) setName(v, guess);
                    else {
                      setDraft('');
                      setNaming(v);
                    }
                  }}
                >
                  {v.named ? 'Clear' : guess ? `Name ${guess}` : 'Name…'}
                </RowButton>
              }
            />
          );
        })}
      </SettingsCard>
      <p className="mb-7 px-0.5 text-[0.7812rem] leading-[1.45] text-ink-secondary">
        Voice prints stay in the app&apos;s own store and are never part of an export unless you ask for them.
      </p>

      <SettingsDialog
        open={naming !== null}
        onOpenChange={(open) => !open && setNaming(null)}
        title={`Name ${naming?.name ?? ''}`}
        description="The name applies in every session this voice is in."
      >
        <TextField
          label="Name"
          value={draft}
          onChange={setDraft}
          placeholder="Name"
          autoFocus
          onEnter={() => naming && draft.trim() && setName(naming, draft)}
        />
        <button
          type="button"
          disabled={!draft.trim()}
          onClick={() => naming && setName(naming, draft)}
          className="mt-4 min-h-12 py-2 w-full rounded-field bg-ink text-[0.9688rem] font-semibold text-paper transition-colors hover:bg-ink-hover disabled:opacity-40"
        >
          Save
        </button>
      </SettingsDialog>
    </>
  );

  if (hideDone) return body;

  return (
    <div className="px-5 pb-16 pt-6">
      {body}
      <button
        type="button"
        onClick={() => router.back()}
        className="mt-6 w-full rounded-field bg-ink p-[17px] text-[1rem] font-semibold text-paper active:opacity-90"
      >
        Done
      </button>
    </div>
  );
}
