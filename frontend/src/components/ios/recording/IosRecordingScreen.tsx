'use client';

import React, { useEffect, useMemo, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { AudioLines, Bookmark, Lock, NotebookPen, Pause, Play, Square } from 'lucide-react';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useConfig } from '@/contexts/ConfigContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { useTranscriptionDrain } from '@/hooks/useTranscriptionDrain';
import { languageName } from '@/components/TranscriptionLanguageSelector';
import { consentWordingFor, deviceRegion } from '@/lib/consentWording';
import { recordingSession, useRecordingSession } from '@/lib/recordingSession';
import { BlipDot, formatClock, useRecordingClock, Waveform } from './recordingUi';
import { IosConsentCard, IosInterruptionSheet, IosRecordingNotes } from './IosRecordingOverlays';
import { IosProcessingView, processingNote } from './IosProcessingView';
import { closeInterruption, resumeAfterInterruption } from './useRecordingSessionBridge';

/** How long "Marked at 12:41" shows before settling on the count. */
const MARK_FEEDBACK_MS = 1400;

const SAVING_STATES = new Set<RecordingStatus>([
  RecordingStatus.STOPPING,
  RecordingStatus.PROCESSING_TRANSCRIPTS,
  RecordingStatus.SAVING,
  RecordingStatus.COMPLETED,
]);

function CircleButton({
  label,
  onClick,
  disabled,
  children,
  badge,
}: {
  label: string;
  onClick: () => void;
  disabled?: boolean;
  children: React.ReactNode;
  badge?: number;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      onClick={onClick}
      disabled={disabled}
      className="relative flex h-[58px] w-[58px] items-center justify-center rounded-full border-[1.5px] border-hairline text-ink transition-transform hover:border-ink-muted active:scale-[0.96] active:bg-surface-raised disabled:opacity-50"
    >
      {children}
      {!!badge && (
        <span className="absolute -right-0.5 -top-0.5 flex h-[19px] min-w-[19px] items-center justify-center rounded-full bg-accent px-[5px] font-mono text-meta text-surface">
          {badge}
        </span>
      )}
    </button>
  );
}

/**
 * The iPhone recording screen (design prototype "Recording"): status, timer,
 * the language being heard, waveform, the latest line, Mark, and Pause · Stop ·
 * Notes. The consent card rises over it at the start; a phone call brings up
 * the interruption sheet. Once Stop is pressed it becomes Processing while the
 * recording is saved.
 */
export function IosRecordingScreen() {
  const { status, isRecording, isPaused, activeDuration } = useRecordingState();
  const { transcripts, meetingTitle } = useTranscripts();
  const { selectedLanguage } = useConfig();
  const { isPausing, isResuming, isStopping, pauseRecording, resumeRecording, stopRecording, discardRecording } =
    useGlobalRecordingControls();
  const drain = useTranscriptionDrain();
  const session = useRecordingSession();
  const seconds = useRecordingClock(activeDuration, isPaused || !isRecording);

  const [notesOpen, setNotesOpen] = useState(false);
  const [justMarkedAt, setJustMarkedAt] = useState<number | null>(null);
  const markTimer = useRef<ReturnType<typeof setTimeout>>();
  useEffect(() => () => clearTimeout(markTimer.current), []);

  const wording = useMemo(() => consentWordingFor(deviceRegion()), []);

  const latestLine = transcripts.length ? transcripts[transcripts.length - 1].text : '';
  const hearing = selectedLanguage === 'auto' ? 'auto' : languageName(selectedLanguage);

  if (SAVING_STATES.has(status)) {
    return (
      <IosProcessingView
        savedSeconds={seconds}
        title={meetingTitle || 'New session'}
        steps={[
          {
            label: 'Transcribed on device',
            meta: drain.active && drain.completed !== null && drain.total > 0 ? `${drain.completed} of ${drain.total}` : undefined,
            state: 'busy',
          },
          {
            label: 'Writing the outcome',
            meta: `${session.markers.length} ${session.markers.length === 1 ? 'marker' : 'markers'}`,
            state: 'wait',
          },
          { label: 'Ready to send', meta: 'waits for you', state: 'wait' },
        ]}
        note={processingNote(seconds * (120 / (48 * 60)))}
        secondaryAction={
          drain.active && drain.total > 0 && !drain.skipping
            ? { label: 'Skip transcription', onClick: drain.skip }
            : undefined
        }
      />
    );
  }

  const mark = () => {
    recordingSession.mark(seconds);
    setJustMarkedAt(seconds);
    clearTimeout(markTimer.current);
    markTimer.current = setTimeout(() => setJustMarkedAt(null), MARK_FEEDBACK_MS);
  };

  const markLabel =
    justMarkedAt !== null
      ? `Marked at ${formatClock(justMarkedAt)}`
      : session.markers.length
        ? `${session.markers.length} marked`
        : 'Mark this moment';

  const interrupted = session.interruptedAt !== null;
  const running = isRecording && !isPaused;

  return (
    <div
      className="relative flex h-full w-full flex-1 animate-rise flex-col bg-surface px-6 motion-reduce:animate-none"
      style={{
        paddingTop: 'calc(env(safe-area-inset-top) + 18px)',
        paddingBottom: 'calc(env(safe-area-inset-bottom) + 24px)',
      }}
    >
      <div className="flex items-center justify-between">
        <div
          className={`flex items-center gap-2 font-mono text-meta uppercase tracking-[0.14em] ${isPaused ? 'text-ink-muted' : 'text-record'}`}
        >
          <BlipDot pulsing={running} />
          <span>{isPaused ? 'Paused' : 'Recording'}</span>
        </div>
        <div className="flex items-center gap-1.5 font-mono text-meta uppercase tracking-[0.1em] text-ink-muted">
          <Lock aria-hidden className="h-3 w-3" strokeWidth={2} />
          <span>On device</span>
        </div>
      </div>

      <div className="mt-[52px] flex flex-col items-center gap-4">
        <div
          role="timer"
          aria-label={`Recorded ${formatClock(seconds)}`}
          className="font-mono text-[58px] font-normal tabular-nums tracking-[-0.03em] text-ink"
        >
          {formatClock(seconds)}
        </div>
        <div className="flex items-center gap-2 rounded-full border border-hairline bg-surface-raised px-3.5 py-[7px] text-[14px] text-ink-secondary">
          <AudioLines aria-hidden className="h-[15px] w-[15px]" strokeWidth={1.8} />
          <span>
            Hearing <strong className="font-semibold text-ink">{hearing}</strong>
          </span>
        </div>
      </div>

      <Waveform running={running} />

      <div className="mt-8 min-h-[84px]" aria-live="polite">
        <AnimatePresence mode="wait">
          {!isPaused && latestLine && (
            <motion.p
              key={latestLine}
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.6 }}
              className="line-clamp-3 text-center font-serif text-[19px] leading-[1.45] text-ink-secondary"
            >
              {latestLine}
            </motion.p>
          )}
        </AnimatePresence>
      </div>

      <div className="mt-auto flex flex-col items-center gap-5">
        <button
          type="button"
          onClick={mark}
          className={`flex min-h-11 items-center gap-[9px] rounded-full border-[1.5px] px-5 py-[11px] text-[14px] font-semibold transition-colors active:scale-[0.97] ${
            justMarkedAt !== null ? 'border-ink bg-ink text-surface' : 'border-hairline text-ink hover:border-ink-muted'
          }`}
        >
          <Bookmark
            aria-hidden
            className="h-4 w-4"
            strokeWidth={1.9}
            fill={session.markers.length ? 'currentColor' : 'none'}
          />
          <span>{markLabel}</span>
        </button>
        <div className="flex items-center gap-[26px]">
          <CircleButton
            label={isPaused ? 'Resume recording' : 'Pause recording'}
            onClick={isPaused ? resumeRecording : pauseRecording}
            disabled={isPausing || isResuming || isStopping || interrupted}
          >
            {isPaused ? (
              <Play className="h-5 w-5" strokeWidth={1.9} />
            ) : (
              <Pause className="h-5 w-5" strokeWidth={1.9} />
            )}
          </CircleButton>
          <button
            type="button"
            aria-label="Stop"
            onClick={stopRecording}
            disabled={isStopping}
            className="flex h-[82px] w-[82px] items-center justify-center rounded-full bg-ink text-surface shadow-[0_12px_32px_rgba(17,17,16,0.24)] transition-transform active:scale-[0.96] disabled:opacity-60"
          >
            <Square className="h-6 w-6" fill="currentColor" strokeWidth={0} />
          </button>
          <CircleButton label="Type a note" onClick={() => setNotesOpen(true)} badge={session.notes.length}>
            <NotebookPen className="h-5 w-5" strokeWidth={1.8} />
          </CircleButton>
        </div>
      </div>

      {notesOpen && (
        <IosRecordingNotes
          seconds={seconds}
          paused={!running}
          notes={session.notes}
          onAdd={(text) => recordingSession.addNote(seconds, text)}
          onClose={() => setNotesOpen(false)}
        />
      )}

      <IosConsentCard
        open={isRecording && session.consentPending}
        seconds={seconds}
        wording={wording}
        onConfirm={() =>
          recordingSession.confirmConsent({
            announcedAt: new Date().toISOString(),
            region: wording.region,
            language: wording.language,
            wording: wording.text,
          })
        }
        onDiscard={() => {
          recordingSession.reset();
          discardRecording();
        }}
      />

      <IosInterruptionSheet
        open={interrupted && !session.consentPending}
        seconds={seconds}
        onResume={resumeAfterInterruption}
        onStopAndKeep={() => {
          closeInterruption();
          stopRecording();
        }}
      />
    </div>
  );
}
