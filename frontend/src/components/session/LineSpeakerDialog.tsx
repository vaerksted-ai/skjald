'use client';

import React, { useEffect, useRef, useState } from 'react';
import { type SessionLine, type SessionVoice, type SessionView, sessionService } from '@/services/sessionService';
import { NO_VOICE_ID, SpeakerPicker } from './SpeakerPicker';
import { inviteNames } from './speakerNames';

/**
 * Names or reassigns the voice of one transcript line, opened from the speaker's name over it.
 * The transcript is where the voice can be heard, so the dialog offers "Hear it" for the line.
 */
export function LineSpeakerDialog({
  session,
  line,
  onHear,
  onClose,
  onChanged,
}: {
  session: SessionView;
  line: SessionLine | null;
  onHear: (t: number) => void;
  onClose: () => void;
  onChanged: () => void | Promise<void>;
}) {
  const [voices, setVoices] = useState<SessionVoice[]>([]);
  const [guesses, setGuesses] = useState<string[]>([]);
  // The card animates out after `line` is gone; keep what it was showing.
  const shown = useRef<SessionLine | null>(null);
  if (line) shown.current = line;
  const current = line ?? shown.current;

  const invite = session.calendarEvent?.attendees;
  const hasInvite = inviteNames(invite).length > 0;
  useEffect(() => {
    if (!line) return;
    let cancelled = false;
    sessionService
      .getVoices(session.id)
      .then((v) => !cancelled && setVoices(v))
      .catch(() => !cancelled && setVoices([]));
    if (!hasInvite) {
      sessionService
        .attendeeGuesses(session.id)
        .then((g) => !cancelled && setGuesses(g))
        .catch(() => {});
    }
    return () => {
      cancelled = true;
    };
  }, [line, session.id, hasInvite]);

  const speakerId = current?.speakerId ?? null;
  // A line with no speaker has no voice to name: the dialog gives that one line to a person (a stand-in voice that cannot be named).
  const voice: SessionVoice | null =
    line && !speakerId
      ? { id: NO_VOICE_ID, name: 'No speaker', named: false, lines: 0, share: 0, sessions: 1 }
      : line && speakerId
      ? (voices.find((v) => v.id === speakerId) ?? {
          id: speakerId,
          name: line.speakerName ?? 'Speaker',
          named: false,
          lines: 0,
          share: 0,
          sessions: 1,
        })
      : null;

  return (
    <SpeakerPicker
      meetingId={session.id}
      voice={voice}
      line={line}
      meetingVoices={voices}
      attendees={hasInvite ? (invite ?? []) : guesses}
      onHear={line && line.t !== null ? () => onHear(line.t as number) : undefined}
      onClose={onClose}
      onChanged={onChanged}
    />
  );
}
