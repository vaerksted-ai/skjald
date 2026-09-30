'use client';

import React, { useState } from 'react';
import { useRouter } from 'next/navigation';
import { format } from 'date-fns';
import { Check, TriangleAlert } from 'lucide-react';
import { useConfig } from '@/contexts/ConfigContext';
import { deskReducedTransparency } from '@/components/desk/deskUi';
import { primaryButton, secondaryButton } from '@/components/ios/recording/IosProcessingView';
import { isIOSPhoneNow, useIsIOSPhone } from '@/hooks/usePlatform';
import { useTranscribeRest } from '@/hooks/useTranscribeRest';
import {
  completedReason,
  failedBanner,
  failedReason,
  keptRows,
  outcomeFailedNote,
  readPartialLabel,
  workingLabel,
} from '@/lib/processing';
import { formatDurationMinutes } from '@/lib/timeline';
import { processingService, type ProcessingInfo } from '@/services/processingService';
import { sessionService, type SessionView } from '@/services/sessionService';

type OutcomeWrite = 'idle' | 'writing' | 'written' | 'failed' | 'skipped';

const eyebrow = 'font-mono text-eyebrow uppercase text-ink-muted';

function Spinner() {
  return (
    <span
      aria-hidden
      className="h-3.5 w-3.5 shrink-0 animate-spinner rounded-full border-[2.4px] border-paper border-r-transparent"
    />
  );
}

/**
 * Transcription failed (design handoff v4): the transcriber stopped before the
 * end of the recording. Says what is missing and what is still there, why it
 * stopped, and offers to transcribe only the rest - after which the outcome is
 * written from the whole transcript - or to read what there is.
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
  const [session, setSession] = useState(initialSession);
  const [outcome, setOutcome] = useState<OutcomeWrite>('idle');
  const [outcomeError, setOutcomeError] = useState<string | null>(null);

  // The rest is in: take the new transcript, then write the outcome from all of it
  // (the iPhone always does; iPad and Mac follow Settings > auto-summary).
  const rest = useTranscribeRest(meetingId, async () => {
    const [nextInfo, nextSession] = await Promise.all([
      processingService.getInfo(meetingId).catch(() => null),
      sessionService.getSession(meetingId).catch(() => null),
    ]);
    if (nextInfo) setInfo(nextInfo);
    if (nextSession) setSession(nextSession);
    if (!isIOSPhoneNow() && !isAutoSummary) {
      setOutcome('skipped');
      return;
    }
    setOutcome('writing');
    try {
      await sessionService.writeOutcome(meetingId);
      setOutcome('written');
    } catch (e) {
      setOutcome('failed');
      setOutcomeError(e instanceof Error ? e.message : String(e));
    }
  });

  const done = rest.phase === 'done';
  const length = info.audioDuration ?? session?.duration ?? null;
  const meta = [
    session ? format(new Date(session.startedAt), 'EEE d MMMM') : null,
    length !== null ? formatDurationMinutes(length) : null,
    session?.languages.length ? session.languages.map((l) => l.toUpperCase()).join(', ') : null,
  ]
    .filter(Boolean)
    .join(' · ');

  const rows = keptRows({
    audioDuration: length,
    transcribedUntil: info.transcribedUntil,
    lines: session?.lines.length ?? 0,
    notes: session?.extras.notes.length ?? 0,
    marks: session?.extras.markers.length ?? info.markerCount,
  });

  const openSession = (tab: 'outcome' | 'transcript') => {
    sessionService.markOpened(meetingId).catch(() => {});
    router.push(`/meeting-details?id=${encodeURIComponent(meetingId)}&tab=${tab}`);
  };

  let primary: { label: string; busy: boolean; onClick: () => void };
  if (done) {
    primary =
      outcome === 'idle' || outcome === 'writing'
        ? { label: 'Writing the outcome', busy: true, onClick: () => {} }
        : { label: 'Open the full outcome', busy: false, onClick: () => openSession('outcome') };
  } else if (rest.phase === 'running') {
    primary = { label: workingLabel(info.transcribedUntil, info.audioDuration), busy: true, onClick: () => {} };
  } else if (rest.phase === 'error') {
    primary = { label: 'Retry', busy: false, onClick: rest.start };
  } else {
    primary = { label: 'Transcribe the rest', busy: false, onClick: rest.start };
  }

  const progressLine = rest.phase === 'running' && rest.progress ? rest.progress.message : null;
  const problem = rest.phase === 'error' ? rest.error : outcome === 'failed' ? outcomeFailedNote(outcomeError) : null;

  return (
    <div className="flex min-h-0 flex-1 animate-fade flex-col">
      <header
        className={`flex shrink-0 items-center border-b-[0.5px] border-ink/[0.16] bg-paper/[0.72] shadow-[inset_0_0.5px_0_rgba(255,255,255,0.85)] backdrop-blur-[30px] backdrop-saturate-[1.8] ${deskReducedTransparency} ${
          phone ? 'px-4' : 'px-[26px]'
        }`}
        style={{ height: 'calc(62px + env(safe-area-inset-top))', paddingTop: 'env(safe-area-inset-top)' }}
      >
        <div className="min-w-0">
          <h1 className="truncate text-[15.5px] font-semibold tracking-[-0.015em] text-ink">{info.title}</h1>
          <div className="mt-0.5 truncate font-mono text-[10.5px] uppercase tracking-[0.08em] text-ink-muted">{meta}</div>
        </div>
      </header>

      <div
        className={`min-h-0 flex-1 overflow-y-auto pb-[60px] ${phone ? 'px-5 pt-[22px]' : 'px-[26px] pt-[30px]'}`}
        style={phone ? { paddingBottom: 'calc(env(safe-area-inset-bottom) + 60px)' } : undefined}
      >
        <div className="max-w-[640px]">
          {!done && (
            <div className="flex items-start gap-[11px] rounded-[14px] border border-signal/30 bg-signal/5 px-4 py-[15px]">
              <TriangleAlert aria-hidden className="mt-0.5 h-4 w-4 shrink-0 text-signal" strokeWidth={2} />
              <p className="flex-1 text-pretty text-[15px] leading-[1.5] text-ink">{failedBanner(info.transcribedUntil)}</p>
            </div>
          )}

          <h2 className={`${eyebrow} pb-0.5 pt-7`}>What you still have</h2>
          <ul>
            {rows.map((row) => (
              <li key={row.label} className="flex items-center gap-3 border-t border-hairline py-3.5">
                <Check aria-hidden className="h-[15px] w-[15px] shrink-0 text-accent" strokeWidth={2.4} />
                <span className="flex-1 text-[16px] text-ink">{row.label}</span>
                <span className="text-right font-mono text-meta uppercase text-ink-muted">{row.meta}</span>
              </li>
            ))}
          </ul>

          <h2 className={`${eyebrow} border-t border-hairline pb-2.5 pt-6`}>Why it stopped</h2>
          <p className="text-pretty font-serif text-[18px] leading-[1.5] text-ink-secondary">
            {done
              ? completedReason(info.audioDuration, outcome === 'written')
              : failedReason(info.failureReason)}
          </p>

          <div className="mt-[26px] flex flex-wrap gap-2.5">
            <button
              type="button"
              onClick={primary.onClick}
              aria-busy={primary.busy}
              className={`${primaryButton} inline-flex items-center gap-2.5`}
            >
              {primary.busy && <Spinner />}
              <span>{primary.label}</span>
            </button>
            {!done && (
              <button type="button" onClick={() => openSession('transcript')} className={secondaryButton}>
                {readPartialLabel(info.transcribedUntil)}
              </button>
            )}
          </div>

          <div aria-live="polite" className="mt-4 text-[14px] leading-[1.45]">
            {problem && <p className="text-signal">{problem}</p>}
            {progressLine && <p className="font-mono text-meta text-ink-muted">{progressLine}</p>}
          </div>
        </div>
      </div>
    </div>
  );
}
