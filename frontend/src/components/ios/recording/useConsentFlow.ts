'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { toast } from 'sonner';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { announcementRequired, buildConsentRecord, confirmState, nextRegion } from '@/lib/consentFlow';
import { cloudSendFor, consentWordingFor, type CloudSend } from '@/lib/consentWording';
import { recordingSession, useRecordingSession } from '@/lib/recordingSession';
import { consentService, type ConsentSettings } from '@/services/consentService';
import { processOnService } from '@/services/processOnService';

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
  const { isRecording, status } = useRecordingState();
  // The card is up while the recording is still starting; it can act once it is live.
  const starting = status === RecordingStatus.STARTING;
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

  // Whether this take goes to Skjald Cloud, which the announcement has to say. Undefined until known: the
  // card waits for it, so it never shows "stays on my machine" for a meeting that does not.
  const [cloud, setCloud] = useState<CloudSend | null | undefined>(undefined);
  useEffect(() => {
    if (!session.consentPending) return;
    let live = true;
    processOnService
      .get()
      .then((setting) => live && setCloud(cloudSendFor(setting)))
      // Unknown: the line is a conditional ("If I send it to Skjald Cloud"), so it is the safe one to show.
      .catch(() => live && setCloud('audio'));
    return () => {
      live = false;
      setCloud(undefined);
    };
  }, [session.consentPending]);

  const wording = useMemo(
    () => (region === undefined || cloud === undefined ? null : consentWordingFor(region, cloud)),
    [region, cloud],
  );

  const pending = (isRecording || starting) && session.consentPending && settings !== null;

  // Settings > Announce before recording. Where nobody has to agree and it is off, the take
  // is simply kept: no screen, and no consent record.
  const [announce, setAnnounce] = useState<boolean | null>(null);
  useEffect(() => {
    if (!(isRecording || starting) || !session.consentPending) return;
    let live = true;
    consentService.getAnnounce().then((a) => live && setAnnounce(a));
    return () => {
      live = false;
      setAnnounce(null);
    };
  }, [isRecording, starting, session.consentPending]);
  const skip = pending && announce !== null && !announcementRequired(announce, strict);
  useEffect(() => {
    if (skip) recordingSession.skipConsent();
  }, [skip]);

  // Whether the backend really holds this take. Unknown until asked, and the screen waits for
  // the answer so it never promises more than it did.
  const show = pending && announce !== null && !skip;
  const [held, setHeld] = useState<boolean | null>(null);
  // Only asked once the recording is live: before that the backend has nothing to report.
  useEffect(() => {
    if (!show || !isRecording) return;
    let live = true;
    consentService.isHeld().then((h) => live && setHeld(h));
    return () => {
      live = false;
      setHeld(null);
    };
  }, [show, isRecording]);
  const ready = isRecording && held !== null;

  // The meeting's invite is the starting list: first the event Record was tapped for (a reminder,
  // the Home "Today" row), whose attendees the start left on the session; else, where everyone
  // must agree, whichever calendar event is on now. (Only the strict card shows the list.)
  const invited = session.calendarAttendees;
  useEffect(() => {
    if (!show) return;
    if (invited.length > 0) {
      recordingSession.seedParticipants(invited);
      return;
    }
    if (!strict) return;
    let live = true;
    consentService.expectedParticipants().then((names) => live && recordingSession.seedParticipants(names));
    return () => {
      live = false;
    };
  }, [show, strict, invited]);

  const working = useRef(false);

  const discard = useCallback(async () => {
    if (working.current || !ready) return;
    working.current = true;
    try {
      await discardRecording();
    } finally {
      working.current = false;
    }
  }, [discardRecording, ready]);

  const confirm = useCallback(async () => {
    if (working.current || !wording || !ready) return;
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
  }, [strict, wording, ready]);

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
    /** The screen is up: the setting and the toggle are known (while starting, its buttons wait for `ready`). */
    open: show,
    /** The recording is live and the hold is known: Not now and Record can act. */
    ready,
    /** The take is waiting on the announcement (or on knowing whether one is needed). */
    pending: session.consentPending,
    wording,
    region: region ?? '',
    strict,
    held: held ?? session.heldForConsent,
    confirm,
    discard,
    cycleRegion,
  };
}
