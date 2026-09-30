'use client';

import React, { useEffect, useRef, useState } from 'react';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useConfig } from '@/contexts/ConfigContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { useHeardLanguages } from '@/hooks/useHeardLanguages';
import { useTranscriptionDrain } from '@/hooks/useTranscriptionDrain';
import { DeskSavingView } from './DeskSavingView';
import { activeInterruption } from '@/lib/interruptionCopy';
import { recordingSession, useRecordingSession } from '@/lib/recordingSession';
import { formatClock, RecordingFace, useRecordingClock } from '@/components/ios/recording/recordingUi';
import { IosConsentCard, IosInterruptionCard, IosRecordingNotes } from '@/components/ios/recording/IosRecordingOverlays';
import { closeInterruption, resumeAfterInterruption } from '@/components/ios/recording/useRecordingSessionBridge';
import { useConsentFlow } from '@/components/ios/recording/useConsentFlow';
import { DESK_EVENTS, useDeskEvent, useDeskKind } from './deskUi';

const MARK_FEEDBACK_MS = 1400;

const SAVING_STATES = new Set<RecordingStatus>([
  RecordingStatus.STOPPING,
  RecordingStatus.PROCESSING_TRANSCRIPTS,
  RecordingStatus.SAVING,
  RecordingStatus.COMPLETED,
]);

const DEVICE_NAME = { mac: 'Mac', ipad: 'iPad', other: 'computer' } as const;

/**
 * Recording in the iPad/Mac detail pane (design prototype): status, the big
 * timer, what is being heard and from where, the waveform, the latest line,
 * Mark (⌘M), Pause · Stop · Notes, and the notes rail beside it. The
 * announcement and interruption cards are centred over the pane.
 */
export function DeskRecordingScreen() {
  const { status, isRecording, isPaused, activeDuration } = useRecordingState();
  const { transcripts, meetingTitle } = useTranscripts();
  const { selectedLanguage } = useConfig();
  const { isPausing, isResuming, isStopping, pauseRecording, resumeRecording, stopRecording, discardRecording } =
    useGlobalRecordingControls();
  const drain = useTranscriptionDrain();
  const session = useRecordingSession();
  const consent = useConsentFlow(discardRecording);
  const languages = useHeardLanguages(transcripts, selectedLanguage);
  const seconds = useRecordingClock(activeDuration, isPaused || !isRecording);
  const kind = useDeskKind();

  const [notesOpen, setNotesOpen] = useState(true);
  const [justMarkedAt, setJustMarkedAt] = useState<number | null>(null);
  const markTimer = useRef<ReturnType<typeof setTimeout>>();
  useEffect(() => () => clearTimeout(markTimer.current), []);

  const showMarked = (t: number) => {
    setJustMarkedAt(t);
    clearTimeout(markTimer.current);
    markTimer.current = setTimeout(() => setJustMarkedAt(null), MARK_FEEDBACK_MS);
  };
  const mark = () => {
    if (!isRecording) return;
    recordingSession.mark(seconds);
    showMarked(seconds);
  };
  // ⌘M is marked by the shell (so it works from any screen); here it only shows.
  useDeskEvent(DESK_EVENTS.mark, (e) => showMarked((e.detail as { t: number } | null)?.t ?? seconds));

  // After Stop: a screen about finishing, not a frozen recording screen.
  if (SAVING_STATES.has(status)) {
    return (
      <DeskSavingView
        status={status}
        title={meetingTitle || 'New session'}
        seconds={seconds}
        markers={session.markers}
        notes={session.notes}
        transcripts={transcripts}
        drain={drain}
      />
    );
  }

  const markLabel =
    justMarkedAt !== null
      ? `Marked at ${formatClock(justMarkedAt)}`
      : session.markers.length
        ? `${session.markers.length} marked`
        : 'Mark this moment';

  const running = isRecording && !isPaused;
  // A call outranks the battery warning, and neither shows over the announcement.
  const cause = session.consentPending ? null : activeInterruption(session);
  const stopAndKeep = () => {
    if (cause === 'call') closeInterruption();
    recordingSession.dismissBattery();
    stopRecording();
  };

  return (
    <div className="relative flex min-h-0 flex-1 animate-fade bg-paper motion-reduce:animate-none">
      <RecordingFace
        variant="desk"
        seconds={seconds}
        running={running}
        paused={isPaused}
        languages={languages}
        latestLine={transcripts.length ? transcripts[transcripts.length - 1].text : ''}
        mark={{
          label: markLabel,
          justMarked: justMarkedAt !== null,
          hasMarkers: session.markers.length > 0,
          onMark: mark,
          shortcut: kind === 'mac' ? '⌘M' : undefined,
        }}
        transport={{
          onTogglePause: isPaused ? resumeRecording : pauseRecording,
          pauseDisabled: isPausing || isResuming || isStopping || session.interruptedAt !== null,
          onStop: stopRecording,
          stopDisabled: isStopping,
          noteCount: session.notes.length,
          notesOpen,
          onToggleNotes: () => setNotesOpen((open) => !open),
        }}
      />

      {notesOpen && (
        <IosRecordingNotes
          variant="rail"
          seconds={seconds}
          notes={session.notes}
          onAdd={(text) => recordingSession.addNote(seconds, text)}
        />
      )}

      {consent.wording && (
        <IosConsentCard
          open={consent.open}
          seconds={seconds}
          wording={consent.wording}
          strict={consent.strict}
          held={consent.held}
          onConfirm={consent.confirm}
          onDiscard={consent.discard}
        />
      )}

      <IosInterruptionCard
        cause={cause}
        seconds={seconds}
        mac={kind === 'mac'}
        deviceName={DEVICE_NAME[kind]}
        batteryLevel={session.lowBattery}
        onPrimary={cause === 'call' ? resumeAfterInterruption : recordingSession.dismissBattery}
        onStopAndKeep={stopAndKeep}
      />
    </div>
  );
}
