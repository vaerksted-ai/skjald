'use client';

import React, { useCallback, useEffect, useRef, useState } from 'react';
import { useRouter } from 'next/navigation';
import { useConfig } from '@/contexts/ConfigContext';
import { deviceWordNow, isIOSPhoneNow } from '@/hooks/usePlatform';
import {
  outcomeFailedNote,
  outcomeFromSummary,
  processingSteps,
  sendFromDeliveries,
  type OutcomeState,
  type SendState,
} from '@/lib/processing';
import { processingService, watchOutcome, type ProcessingInfo } from '@/services/processingService';
import { sessionService, type SessionView } from '@/services/sessionService';
import { TranscriptionFailedView } from '@/components/processing/TranscriptionFailedView';
import { IosProcessingView, processingNote } from './IosProcessingView';

const POLL_MS = 2000;
/** The outcome is written once per visit; a reload must not start it twice. */
const started = new Set<string>();

const sessionRoute = (meetingId: string) => `/meeting-details?id=${encodeURIComponent(meetingId)}`;

/**
 * What comes after Stop or an import (design handoff v4). When the transcriber
 * stopped early this is the failed-transcription screen; otherwise Processing,
 * which writes the outcome and follows it and the automatic send. Leaving is
 * fine: the work runs in the Rust core, and the outcome-ready notification says
 * when it is done.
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
  // Decided once, on arrival: the failed screen stays up while the rest is transcribed.
  return loaded.info.partial ? (
    <TranscriptionFailedView meetingId={meetingId} initialInfo={loaded.info} initialSession={loaded.session} />
  ) : (
    <OutcomeProgress meetingId={meetingId} info={loaded.info} session={loaded.session} />
  );
}

function OutcomeProgress({
  meetingId,
  info,
  session,
}: {
  meetingId: string;
  info: ProcessingInfo;
  session: SessionView | null;
}) {
  const router = useRouter();
  const { isAutoSummary } = useConfig();
  const [outcome, setOutcome] = useState<OutcomeState>('writing');
  const [error, setError] = useState<string | null>(null);
  const [send, setSend] = useState<SendState>('pending');
  const outcomeRef = useRef(outcome);
  outcomeRef.current = outcome;
  const sendRef = useRef(send);
  sendRef.current = send;
  // While the write request is in flight the summary row may still show the
  // previous attempt ("failed"); the poll must not read that as this attempt.
  const requesting = useRef(false);
  // The iPhone always writes; iPad and Mac follow Settings > auto-summary.
  const writes = isIOSPhoneNow() || isAutoSummary;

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
        onSendComplete: (ok) => setSend(ok ? 'sent' : 'failed'),
      }),
    [meetingId],
  );

  useEffect(() => {
    let stopped = false;
    const poll = async () => {
      if (stopped) return;
      try {
        if (outcomeRef.current === 'writing' && !requesting.current) {
          const next = outcomeFromSummary(await processingService.getSummary(meetingId));
          if (next.state !== 'writing') {
            setOutcome(next.state);
            setError(next.error);
          }
        } else if (outcomeRef.current === 'written' && info.ruleDestination && sendRef.current === 'pending') {
          setSend(sendFromDeliveries(await processingService.listSends(meetingId)));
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
  }, [meetingId, info.ruleDestination]);

  const steps = processingSteps({
    device: deviceWordNow(),
    languages: session?.languages ?? [],
    imported: info.imported,
    markerCount: session?.extras.markers.length ?? info.markerCount,
    noteCount: session?.extras.notes.length ?? 0,
    tag: info.tag,
    ruleDestination: info.ruleDestination,
    outcome,
    send,
  });

  const openSession = () => {
    sessionService.markOpened(meetingId).catch(() => {});
    router.push(sessionRoute(meetingId));
  };

  return (
    <IosProcessingView
      savedSeconds={info.duration}
      title={info.title}
      steps={steps}
      note={
        outcome === 'failed'
          ? outcomeFailedNote(error)
          : processingNote(info.estimateSeconds, info.imported, info.duration)
      }
      onSeeOutcome={openSession}
      secondaryAction={outcome === 'failed' ? { label: 'Write it again', onClick: write } : undefined}
    />
  );
}
