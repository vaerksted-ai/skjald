'use client';

import React, { useEffect, useRef, useState } from 'react';
import { toast } from 'sonner';
import { type SessionLine, type SessionVoice, type SessionView, sessionService } from '@/services/sessionService';
import { planAssign } from './lineCorrection';
import { type OtherSpeaker, RenameVoiceDialog } from './SpeakerDialog';
import { ME_SPEAKER_ID, nameSuggestions, inviteNames } from './speakerNames';

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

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
  // A line with no speaker has no voice to name; the dialog is not offered for it.
  const voice: SessionVoice | null =
    line && speakerId
      ? (voices.find((v) => v.id === speakerId) ?? {
          id: speakerId,
          name: line.speakerName ?? 'Speaker',
          named: false,
          lines: 0,
          share: 0,
          sessions: 1,
        })
      : null;
  const others: OtherSpeaker[] = session.speakers.filter((s) => s.id !== speakerId);

  const save = async (v: SessionVoice, name: string) => {
    try {
      await sessionService.nameVoice(v.id, name);
      onClose();
      await onChanged();
    } catch (e) {
      onClose();
      toast.error('The name could not be saved', { description: message(e) });
    }
  };

  const assign = async (v: SessionVoice, other: OtherSpeaker, everyLine: boolean) => {
    try {
      const plan = planAssign(v.id, line?.id ?? '', other, everyLine);
      if (plan.renameVoice) await sessionService.renameSpeaker(session.id, plan.renameVoice.speakerId, plan.renameVoice.name);
      if (plan.editLine && line) await sessionService.editLine(session.id, plan.editLine.lineId, null, plan.editLine.speakerId);
      onClose();
      await onChanged();
    } catch (e) {
      onClose();
      toast.error('The speaker could not be changed', { description: message(e) });
    }
  };

  return (
    <RenameVoiceDialog
      voice={voice}
      guesses={voice ? nameSuggestions(hasInvite ? invite : guesses, voices, voice.id) : []}
      others={others}
      canName={speakerId !== ME_SPEAKER_ID}
      onHear={line && line.t !== null ? () => onHear(line.t as number) : undefined}
      onClose={onClose}
      onSave={save}
      onAssign={assign}
    />
  );
}
