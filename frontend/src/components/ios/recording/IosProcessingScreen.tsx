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
import { Reels, ReelsAction } from '@/components/processing/Reels';
import { TranscriptionFailedView } from '@/components/processing/TranscriptionFailedView';
import {
  CLOUD_CANCELLED_COPY,
  canCancelCloud,
  classifyCloudError,
  cloudFailureCopy,
  cloudStageFor,
  cloudStageText,
  formatPeriodDay,
  resetsFromError,
  uploadProgress,
} from '@/lib/cloudState';
import { SETTINGS_FLAGS } from '@/components/settings/model';
import { cloudService, useCloudMode, useCloudResume } from '@/services/cloudService';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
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
  // Jobs that finished while the app was away are picked up on arrival and on every return.
  useCloudResume(SETTINGS_FLAGS.skjaldCloud);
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

/**
 * Cloud runs only: where the recording is (sending, transcribing, writing). Upload bytes come
 * from the optional `cloud-upload-progress` event ({ meetingId, sentBytes, totalBytes }); without
 * it the sending stage is indeterminate. The transcript's reach is polled from the core.
 */
function useCloudStage(meetingId: string, enabled: boolean) {
  const [upload, setUpload] = useState<number | null>(null);
  const [info, setInfo] = useState<ProcessingInfo | null>(null);
  const sawTranscript = useRef(false);

  useEffect(() => {
    if (!enabled) return;
    let off: (() => void) | null = null;
    let cancelled = false;
    listen<{ meetingId?: string; meeting_id?: string; sentBytes?: number; totalBytes?: number; sent_bytes?: number; total_bytes?: number }>(
      'cloud-upload-progress',
      (e) => {
        const p = e.payload;
        if ((p.meetingId ?? p.meeting_id) !== meetingId) return;
        setUpload(uploadProgress(p.sentBytes ?? p.sent_bytes, p.totalBytes ?? p.total_bytes));
      },
    )
      .then((u) => (cancelled ? u() : (off = u)))
      .catch(() => {});
    const poll = () =>
      processingService
        .getInfo(meetingId)
        .then((next) => {
          if ((next.transcribedUntil ?? 0) > 0) sawTranscript.current = true;
          setInfo(next);
        })
        .catch(() => {});
    void poll();
    const timer = setInterval(poll, POLL_MS);
    return () => {
      cancelled = true;
      off?.();
      clearInterval(timer);
    };
  }, [meetingId, enabled]);

  const stage = cloudStageFor({
    uploadFraction: upload,
    transcribedUntil: info?.transcribedUntil ?? null,
    audioDuration: info?.audioDuration ?? null,
    sawTranscript: sawTranscript.current,
  });
  return { stage, text: cloudStageText(stage, upload) };
}

function OutcomeProgress({ meetingId, info }: { meetingId: string; info: ProcessingInfo }) {
  const router = useRouter();
  const phone = useIsIOSPhone();
  const { isAutoSummary } = useConfig();
  const [outcome, setOutcome] = useState<OutcomeState>('writing');
  const [error, setError] = useState<string | null>(null);
  const [cancelled, setCancelled] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const outcomeRef = useRef(outcome);
  outcomeRef.current = outcome;
  // While the write request is in flight the summary row may still show the
  // previous attempt ("failed"); the poll must not read that as this attempt.
  const requesting = useRef(false);
  // The iPhone always writes; iPad and Mac follow Settings > auto-summary.
  const writes = isIOSPhoneNow() || isAutoSummary;
  const elapsed = useElapsedSeconds();
  const cloud = useCloudMode();
  const cloudStage = useCloudStage(meetingId, cloud);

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

  const cancel = useCallback(async () => {
    setCancelling(true);
    try {
      await cloudService.cancelJob(meetingId);
      setCancelled(true);
    } catch (e) {
      console.warn('[Processing] could not cancel the cloud job:', e);
      toast.error('Could not cancel', { description: e instanceof Error ? e.message : String(e) });
    } finally {
      setCancelling(false);
    }
  }, [meetingId]);

  const openSession = useCallback(() => {
    sessionService.markOpened(meetingId).catch(() => {});
    router.replace(sessionRoute(meetingId));
  }, [meetingId, router]);

  // It ends in the outcome.
  useEffect(() => {
    if (outcome === 'written') openSession();
  }, [outcome, openSession]);

  if (cancelled) {
    return (
      <ProcessingPage eyebrow="Cancelled" title={CLOUD_CANCELLED_COPY.title} body={CLOUD_CANCELLED_COPY.body}>
        <GlassButton label="Open the session" onClick={openSession} />
        <SunsetButton
          label="Send it again"
          onClick={() => {
            setCancelled(false);
            void write();
          }}
        />
      </ProcessingPage>
    );
  }

  if (outcome === 'failed' && cloud) {
    return <CloudFailure error={error} onOpen={openSession} onRetry={write} />;
  }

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
      cloud={cloud}
      text={cloud ? cloudStage.text : undefined}
      line={writeUpLineIndex({ transcribing: false, elapsedSeconds: elapsed, estimateSeconds: info.estimateSeconds })}
      length={formatClock(info.duration)}
    >
      {cloud && canCancelCloud(cloudStage.stage) && (
        <ReelsAction label={cancelling ? 'Cancelling…' : 'Cancel'} onClick={() => void cancel()} />
      )}
    </Reels>
  );
}

/**
 * A cloud run that failed, in the class the core's message falls in: sign in, buy or renew the
 * plan, update the app (text only), wait for the words to come back, or try again. The recording is always kept, and "Keep the
 * recording and try later" opens the session as it is.
 */
function CloudFailure({ error, onOpen, onRetry }: { error: string | null; onOpen: () => void; onRetry: () => void }) {
  const router = useRouter();
  const [resets, setResets] = useState('');
  const kind = classifyCloudError(error);
  useEffect(() => {
    if (kind !== 'quota') return;
    const fromError = resetsFromError(error);
    if (fromError) {
      setResets(fromError);
      return;
    }
    cloudService
      .status()
      .then((s) => setResets(formatPeriodDay(s.usage?.periodEnd)))
      .catch(() => {});
  }, [kind, error]);
  const copy = cloudFailureCopy(kind, resets);
  const primary = copy.primary;
  return (
    <ProcessingPage eyebrow="Unfinished" title={copy.title} body={copy.body} problem={kind === 'other' ? error : null}>
      <GlassButton label="Keep the recording and try later" onClick={onOpen} />
      {primary && primary.action !== 'wait' && (
        <SunsetButton
          label={primary.label}
          onClick={primary.action === 'buy' || primary.action === 'sign_in' ? () => router.push('/settings') : onRetry}
        />
      )}
    </ProcessingPage>
  );
}
