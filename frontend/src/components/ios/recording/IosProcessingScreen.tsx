'use client';

import React, { useCallback, useEffect, useRef, useState } from 'react';
import { useRouter } from 'next/navigation';
import { useConfig } from '@/contexts/ConfigContext';
import { isIOSPhoneNow, useIsIOSPhone } from '@/hooks/usePlatform';
import {
  outcomeFailedNote,
  outcomeFromSummary,
  writeUpLineIndex,
  type OutcomeState,
} from '@/lib/processing';
import { processingService, watchOutcome, type ProcessingInfo } from '@/services/processingService';
import { sessionService, type SessionView } from '@/services/sessionService';
import { GlassButton, ProcessingPage, SunsetButton } from '@/components/processing/ProcessingPage';
import { Reels } from '@/components/processing/Reels';
import { TranscriptionFailedView } from '@/components/processing/TranscriptionFailedView';
import { formatClock } from './recordingUi';

const POLL_MS = 2000;
/** The outcome is written once per visit; a reload must not start it twice. */
const started = new Set<string>();

const sessionRoute = (meetingId: string) => `/meeting-details?id=${encodeURIComponent(meetingId)}`;

/**
 * What comes after Done or an import (design handoff v5): the reels while the outcome is
 * written, ending in the outcome itself. When the transcriber stopped early this is the
 * Unfinished page instead. Leaving is fine: the work runs in the Rust core, and the
 * outcome-ready notification says when it is done (the core posts it while backgrounded).
 */
export function IosProcessingScreen({ meetingId }: { meetingId: string }) {
  const router = useRouter();
  const [loaded, setLoaded] = useState<{ info: ProcessingInfo; session: SessionView | null } | null>(null);

  useEffect(() => {
    let cancelled = false;
    Promise.all([processingService.getInfo(meetingId), sessionService.getSession(meetingId).catch(() => null)])
      .then(([info, session]) => {
        if (!cancelled) setLoaded({ info, session });
      })
      .catch((e) => {
        // The session itself is always safe to open.
        console.error('[Processing] no processing info:', e);
        if (!cancelled) router.replace(sessionRoute(meetingId));
      });
    return () => {
      cancelled = true;
    };
  }, [meetingId, router]);

  if (!loaded) return null;
  // Decided once, on arrival: Unfinished stays up while the rest is transcribed.
  return loaded.info.partial ? (
    <TranscriptionFailedView meetingId={meetingId} initialInfo={loaded.info} initialSession={loaded.session} />
  ) : (
    <OutcomeProgress meetingId={meetingId} info={loaded.info} />
  );
}

/** Whole seconds since mount. */
function useElapsedSeconds(): number {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    const t0 = Date.now();
    const timer = setInterval(() => setSeconds((Date.now() - t0) / 1000), 1000);
    return () => clearInterval(timer);
  }, []);
  return seconds;
}

function OutcomeProgress({ meetingId, info }: { meetingId: string; info: ProcessingInfo }) {
  const router = useRouter();
  const phone = useIsIOSPhone();
  const { isAutoSummary } = useConfig();
  const [outcome, setOutcome] = useState<OutcomeState>('writing');
  const [error, setError] = useState<string | null>(null);
  const outcomeRef = useRef(outcome);
  outcomeRef.current = outcome;
  // While the write request is in flight the summary row may still show the
  // previous attempt ("failed"); the poll must not read that as this attempt.
  const requesting = useRef(false);
  // The iPhone always writes; iPad and Mac follow Settings > auto-summary.
  const writes = isIOSPhoneNow() || isAutoSummary;
  const elapsed = useElapsedSeconds();

  const write = useCallback(async () => {
    setOutcome('writing');
    setError(null);
    requesting.current = true;
    try {
      await sessionService.writeOutcome(meetingId);
    } catch (e) {
      setOutcome('failed');
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      requesting.current = false;
    }
  }, [meetingId]);

  useEffect(() => {
    if (!writes) {
      router.replace(sessionRoute(meetingId));
      return;
    }
    if (!started.has(meetingId)) {
      started.add(meetingId);
      write();
    }
  }, [meetingId, writes, write, router]);

  // Events make it prompt; the poll below is the fallback.
  useEffect(
    () =>
      watchOutcome(meetingId, {
        onWritten: () => setOutcome('written'),
        onFailed: (message) => {
          setOutcome('failed');
          setError(message);
        },
      }),
    [meetingId],
  );

  useEffect(() => {
    let stopped = false;
    const poll = async () => {
      if (stopped || outcomeRef.current !== 'writing' || requesting.current) return;
      try {
        const next = outcomeFromSummary(await processingService.getSummary(meetingId));
        if (next.state !== 'writing') {
          setOutcome(next.state);
          setError(next.error);
        }
      } catch (e) {
        console.warn('[Processing] poll failed:', e);
      }
    };
    poll();
    const timer = setInterval(poll, POLL_MS);
    return () => {
      stopped = true;
      clearInterval(timer);
    };
  }, [meetingId]);

  const openSession = useCallback(() => {
    sessionService.markOpened(meetingId).catch(() => {});
    router.replace(sessionRoute(meetingId));
  }, [meetingId, router]);

  // It ends in the outcome.
  useEffect(() => {
    if (outcome === 'written') openSession();
  }, [outcome, openSession]);

  if (outcome === 'failed') {
    return (
      <ProcessingPage
        eyebrow="Unfinished"
        title="The outcome could not be written."
        body={outcomeFailedNote(error)}
      >
        <GlassButton label="Open the session" onClick={openSession} />
        <SunsetButton label="Write it again" onClick={write} />
      </ProcessingPage>
    );
  }

  return (
    <Reels
      large={!phone}
      line={writeUpLineIndex({ transcribing: false, elapsedSeconds: elapsed, estimateSeconds: info.estimateSeconds })}
      length={formatClock(info.duration)}
    />
  );
}
