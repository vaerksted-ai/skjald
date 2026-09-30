'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { toast } from 'sonner';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { announcementRequired, buildConsentRecord, confirmState, nextRegion } from '@/lib/consentFlow';
import { consentWordingFor } from '@/lib/consentWording';
import { recordingSession, useRecordingSession } from '@/lib/recordingSession';
import { consentService, type ConsentSettings } from '@/services/consentService';

/**
 * The announcement screen's behaviour, shared by the phone and the iPad/Mac screens: which
 * country's wording, whether everyone has to agree, who is expected, and what Record and
 * Not now do to the recording. Where everyone must agree the backend holds the audio in
 * memory until Record.
 *
 * The screen only comes up when Settings > "Announce before recording" is on, or where
 * everyone must agree (see `announcementRequired`); otherwise the take is kept as it is and
 * no consent record is written.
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

  const pending = isRecording && session.consentPending && settings !== null;

  // Settings > Announce before recording. Where nobody has to agree and it is off, the take
  // is simply kept: no screen, and no consent record.
  const [announce, setAnnounce] = useState<boolean | null>(null);
  useEffect(() => {
    if (!isRecording || !session.consentPending) return;
    let live = true;
    consentService.getAnnounce().then((a) => live && setAnnounce(a));
    return () => {
      live = false;
      setAnnounce(null);
    };
  }, [isRecording, session.consentPending]);
  const skip = pending && announce !== null && !announcementRequired(announce, strict);
  useEffect(() => {
    if (skip) recordingSession.skipConsent();
  }, [skip]);

  // Whether the backend really holds this take. Unknown until asked, and the screen waits for
  // the answer so it never promises more than it did.
  const show = pending && announce !== null && !skip;
  const [held, setHeld] = useState<boolean | null>(null);
  useEffect(() => {
    if (!show) return;
    let live = true;
    consentService.isHeld().then((h) => live && setHeld(h));
    return () => {
      live = false;
      setHeld(null);
    };
  }, [show]);

  // Where everyone must agree, the meeting's invite is the starting list.
  useEffect(() => {
    if (!show || !strict) return;
    let live = true;
    consentService.expectedParticipants().then((names) => live && recordingSession.seedParticipants(names));
    return () => {
      live = false;
    };
  }, [show, strict]);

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
      // Whatever is held is released, whether or not the region changed on this screen since.
      if (recordingSession.get().heldForConsent) {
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

  // "Rules for Germany. Tap to change.": DK, DE, FR. Who has agreed is asked again for the new rule.
  const cycleRegion = useCallback(async () => {
    if (!region) return;
    try {
      await consentService.setRegion(nextRegion(region));
      recordingSession.clearAgreements();
    } catch (error) {
      console.warn('[consent] could not change the region:', error);
    }
  }, [region]);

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
    /** The screen is up: the setting is known, so is the toggle, and so is whether the take is held. */
    open: show && held !== null,
    /** The take is waiting on the announcement (or on knowing whether one is needed). */
    pending: session.consentPending,
    wording,
    region: region ?? '',
    strict,
    held: held === true,
    confirm,
    discard,
    cycleRegion,
  };
}
