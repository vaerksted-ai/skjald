'use client';

import React, { useEffect, useMemo, useState } from 'react';
import { toast } from 'sonner';
import { getMyName, setMyName } from '@/lib/myName';
import { type SessionLine, type SessionVoice, sessionService } from '@/services/sessionService';
import { PickSpeakerDialog } from './SpeakerDialog';
import { ME_SPEAKER_ID, type Person, buildPeople, planPick } from './speakerNames';

/** The stand-in voice of a line that has no speaker: only that line can be given to someone. */
export const NO_VOICE_ID = 'no-voice';

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/**
 * "Who is this?" for one voice, from the Who-spoke chips (`line` null: the whole voice) or from a
 * transcript line (`line`: the whole voice or only that line). It reads everyone saved on this device,
 * so a person from another meeting, or you, is one tap, and their voice print keeps growing.
 */
export function SpeakerPicker({
  meetingId,
  voice,
  line = null,
  meetingVoices,
  attendees,
  onHear,
  onClose,
  onChanged,
}: {
  meetingId: string;
  voice: SessionVoice | null;
  line?: SessionLine | null;
  meetingVoices: readonly SessionVoice[];
  /** The invite's names, or the connected calendar's first names. */
  attendees: readonly string[];
  onHear?: () => void;
  onClose: () => void;
  onChanged: () => void | Promise<void>;
}) {
  const [saved, setSaved] = useState<SessionVoice[]>([]);
  const [myName, setMyNameState] = useState<string | null>(null);
  const [suggested, setSuggested] = useState<string | null>(null);
  const voiceId = voice?.id ?? null;
  useEffect(() => {
    if (!voiceId) return;
    let cancelled = false;
    setMyNameState(getMyName());
    sessionService.systemUserName().then((n) => !cancelled && setSuggested(n));
    sessionService
      .listVoices()
      .then((v) => !cancelled && setSaved(v))
      .catch(() => !cancelled && setSaved([]));
    return () => {
      cancelled = true;
    };
  }, [voiceId]);

  const people = useMemo(
    () => buildPeople({ currentId: voice?.id ?? null, meetingVoices, savedVoices: saved, attendees, myName, suggestedMyName: suggested }),
    [voice?.id, meetingVoices, saved, attendees, myName, suggested],
  );

  const finish = async (work: () => Promise<unknown>, failure: string) => {
    try {
      await work();
      onClose();
      await onChanged();
    } catch (e) {
      onClose();
      toast.error(failure, { description: message(e) });
    }
  };

  const apply = (target: { name: string; speakerId: string | null }, everyLine: boolean) => {
    if (!voice) return Promise.resolve();
    const action = planPick(target, { voiceId: voice.id, everyLine: everyLine || !line });
    if (!action) {
      onClose();
      return Promise.resolve();
    }
    return finish(async () => {
      switch (action.type) {
        case 'assign':
          return sessionService.assignKnownVoice(meetingId, voice.id, action.knownId);
        case 'merge':
          return sessionService.renameSpeaker(meetingId, voice.id, action.name);
        case 'name':
          return sessionService.nameVoice(voice.id, action.name);
        case 'line':
          return line && sessionService.editLine(meetingId, line.id, null, action.speakerId);
        case 'lineNamed':
          return line && sessionService.reassignLine(meetingId, line.id, action.name);
      }
    }, 'The speaker could not be changed');
  };

  return (
    <PickSpeakerDialog
      voice={voice}
      people={people}
      hasLine={line !== null}
      canName={voice?.id !== ME_SPEAKER_ID && voice?.id !== NO_VOICE_ID}
      onHear={onHear}
      onClose={onClose}
      onPick={(p: Person, everyLine) => {
        // Choosing "Me" is how the app learns the name.
        if (p.kind === 'me') setMyName(p.name);
        return apply(p, everyLine);
      }}
      onNew={(name, everyLine, asMe) => {
        if (asMe) setMyName(name);
        return apply({ name, speakerId: null }, everyLine);
      }}
      onClear={() => (voice && voice.id !== NO_VOICE_ID ? finish(() => sessionService.nameVoice(voice.id, ''), 'The name could not be cleared') : Promise.resolve())}
    />
  );
}
