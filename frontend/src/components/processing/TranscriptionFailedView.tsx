'use client';

import React, { useEffect, useRef, useState } from 'react';
import { useRouter } from 'next/navigation';
import { useConfig } from '@/contexts/ConfigContext';
import { formatClock } from '@/components/ios/recording/recordingUi';
import { deviceWordNow, isIOSPhoneNow, useIsIOSPhone } from '@/hooks/usePlatform';
import { useTranscribeRest } from '@/hooks/useTranscribeRest';
import { outcomeFailedNote, readPartialLabel, unfinishedBody, unfinishedTitle } from '@/lib/processing';
import { processingService, type ProcessingInfo } from '@/services/processingService';
import { sessionService, type SessionView } from '@/services/sessionService';
import { GlassButton, ProcessingPage, SunsetButton } from './ProcessingPage';
import { Reels } from './Reels';

/**
 * Unfinished (design handoff v5): the transcriber stopped before the end of the recording.
 * One inline page: what happened in a sentence, and two actions. "Read 31 min" opens what
 * there is; "Try again" transcribes only the rest (the reels show while it works), then the
 * outcome is written from the whole transcript and opened.
 */
export function TranscriptionFailedView({
  meetingId,
  initialInfo,
  initialSession,
}: {
  meetingId: string;
  initialInfo: ProcessingInfo;
  initialSession: SessionView | null;
}) {
  const router = useRouter();
  const phone = useIsIOSPhone();
  const { isAutoSummary } = useConfig();
  const [info, setInfo] = useState(initialInfo);
  const [writing, setWriting] = useState(false);
  const [writeError, setWriteError] = useState<string | null>(null);

  const openSession = (tab: 'outcome' | 'transcript') => {
    sessionService.markOpened(meetingId).catch(() => {});
    router.push(`/meeting-details?id=${encodeURIComponent(meetingId)}&tab=${tab}`);
  };

  // The rest is in: take the new numbers, then write the outcome from all of it (the iPhone
  // always does; iPad and Mac follow Settings > auto-summary) and open it.
  const rest = useTranscribeRest(meetingId, async () => {
    const nextInfo = await processingService.getInfo(meetingId).catch(() => null);
    if (nextInfo) setInfo(nextInfo);
    if (!isIOSPhoneNow() && !isAutoSummary) {
      openSession('outcome');
      return;
    }
    setWriting(true);
    try {
      await sessionService.writeOutcome(meetingId);
      openSession('outcome');
    } catch (e) {
      setWriteError(outcomeFailedNote(e instanceof Error ? e.message : String(e)));
      setWriting(false);
    }
  });

  // The recording ended in the background, where Whisper cannot run: nothing failed, the work
  // was put off until now. Start it once on arrival.
  const autoStarted = useRef(false);
  useEffect(() => {
    if (!initialInfo.deferred || autoStarted.current) return;
    autoStarted.current = true;
    void rest.start();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialInfo.deferred]);

  const length = info.audioDuration ?? initialSession?.duration ?? 0;

  if (rest.phase === 'running' || (initialInfo.deferred && rest.phase === 'idle') || writing || (rest.phase === 'done' && !writeError)) {
    return <Reels large={!phone} line={writing ? 1 : 0} length={formatClock(length)} />;
  }

  return (
    <ProcessingPage
      eyebrow="Unfinished"
      title={unfinishedTitle(info.transcribedUntil)}
      body={unfinishedBody(info.failureReason, deviceWordNow())}
      problem={writeError ?? (rest.phase === 'error' ? rest.error : null)}
    >
      <GlassButton label={readPartialLabel(info.transcribedUntil)} onClick={() => openSession('transcript')} />
      <SunsetButton label="Try again" onClick={rest.start} />
    </ProcessingPage>
  );
}
