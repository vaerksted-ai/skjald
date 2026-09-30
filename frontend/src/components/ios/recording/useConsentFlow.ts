'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { toast } from 'sonner';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { buildConsentRecord, confirmState } from '@/lib/consentFlow';
import { consentWordingFor } from '@/lib/consentWording';
import { recordingSession, useRecordingSession } from '@/lib/recordingSession';
import { consentService, type ConsentSettings } from '@/services/consentService';

/**
 * The announcement card's behaviour, shared by the phone and the iPad/Mac
 * screens: which country's wording, whether everyone has to agree, who is
 * expected, and what Confirm and Discard do to the recording. Where everyone
 * must agree the backend holds the audio in memory until Confirm.
 *
 * `discardRecording` is the screen's own (see useGlobalRecordingControls); it also drops
 * what was held.
 */
export function useConsentFlow(discardRecording: () => Promise<void>) {
  const { isRecording } = useRecordingState();
  const session = useRecordingSession();

  // Normally cached by the start (consentService.armHoldForStart); a recording that began
  // without that (a notification's Record) asks now.
  const [fetched, setFetched] = useState<ConsentSettings | null>(null);
  const settings = session.consentSettings ?? fetched;
  useEffect(() => {
    if (session.consentSettings) return;
    let live = true;
    consentService.getSettings().then((s) => live && setFetched(s));
    return () => {
      live = false;
    };
  }, [session.consentSettings]);

  const region = settings?.region;
  const strict = settings?.strict ?? false;
  const wording = useMemo(() => (region === undefined ? null : consentWordingFor(region)), [region]);

  // Whether the backend really holds this take. Unknown until asked, and the card waits for
  // the answer so it never promises more than it did.
  const pending = isRecording && session.consentPending && settings !== null;
  const [held, setHeld] = useState<boolean | null>(null);
  useEffect(() => {
    if (!pending || !strict) return;
    let live = true;
    consentService.isHeld().then((h) => live && setHeld(h));
    return () => {
      live = false;
      setHeld(null);
    };
  }, [pending, strict]);

  // Where everyone must agree, the meeting's invite is the starting list.
  useEffect(() => {
    if (!pending || !strict) return;
    let live = true;
    consentService.expectedParticipants().then((names) => live && recordingSession.seedParticipants(names));
    return () => {
      live = false;
    };
  }, [pending, strict]);

  const working = useRef(false);

  const discard = useCallback(async () => {
    if (working.current) return;
    working.current = true;
    try {
      await discardRecording();
    } finally {
      working.current = false;
    }
  }, [discardRecording]);

  const confirm = useCallback(async () => {
    if (working.current || !wording) return;
    const { participants } = recordingSession.get();
    if (!confirmState(strict, participants).enabled) return;
    working.current = true;
    try {
      if (strict) {
        try {
          await consentService.releaseHold();
        } catch (error) {
          console.error('[consent] releasing the held audio failed:', error);
          toast.error('Part of the recording could not be saved', { description: String(error) });
        }
      }
      recordingSession.confirmConsent(
        buildConsentRecord({ announcedAt: new Date().toISOString(), wording, strict, participants }),
      );
    } finally {
      working.current = false;
    }
  }, [strict, wording]);

  // The held audio has a memory cap. Past it the backend drops what it held, so the take ends.
  const discardRef = useRef(discard);
  discardRef.current = discard;
  useEffect(() => {
    const unlisten = consentService.onHoldOverflow(() => {
      if (!recordingSession.get().consentPending) return;
      toast.info('The take was discarded', {
        description: 'The announcement was not confirmed before the recording had to be dropped, so nothing was kept.',
      });
      discardRef.current();
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  return {
    /** The card is up: the setting is known, and so is whether the take is held. */
    open: pending && (!strict || held !== null),
    wording,
    strict,
    held: held === true,
    confirm,
    discard,
  };
}
