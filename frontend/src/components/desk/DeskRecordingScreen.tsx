'use client';

import React, { useEffect, useMemo, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { Bookmark, Globe } from 'lucide-react';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useConfig } from '@/contexts/ConfigContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { useTranscriptionDrain } from '@/hooks/useTranscriptionDrain';
import { DeskSavingView } from './DeskSavingView';
import { deviceKindNow, hearsSystemAudioNow } from '@/hooks/usePlatform';
import { languageName } from '@/components/TranscriptionLanguageSelector';
import { consentWordingFor, deviceRegion } from '@/lib/consentWording';
import { recordingSession, useRecordingSession } from '@/lib/recordingSession';
import { BlipDot, formatClock, useRecordingClock, Waveform } from '@/components/ios/recording/recordingUi';
import { IosConsentCard, IosInterruptionSheet } from '@/components/ios/recording/IosRecordingOverlays';
import { closeInterruption, resumeAfterInterruption } from '@/components/ios/recording/useRecordingSessionBridge';
import { DESK_EVENTS, useDeskEvent } from './deskUi';

const MARK_FEEDBACK_MS = 1400;

const SAVING_STATES = new Set<RecordingStatus>([
  RecordingStatus.STOPPING,
  RecordingStatus.PROCESSING_TRANSCRIPTS,
  RecordingStatus.SAVING,
  RecordingStatus.COMPLETED,
]);

/**
 * Recording in the iPad/Mac detail pane (design prototype): status, the big
 * timer, what is being heard and from where, the waveform, the latest line,
 * and Mark (⌘M). Pause and Stop live at the foot of the sidebar. The consent
 * card and a call interruption are the phone's, presented as centred cards.
 */
export function DeskRecordingScreen() {
  const { status, isRecording, isPaused, activeDuration } = useRecordingState();
  const { transcripts, meetingTitle } = useTranscripts();
  const { selectedLanguage } = useConfig();
  const { stopRecording, discardRecording } = useGlobalRecordingControls();
  const drain = useTranscriptionDrain();
  const session = useRecordingSession();
  const seconds = useRecordingClock(activeDuration, isPaused || !isRecording);
  const [justMarkedAt, setJustMarkedAt] = useState<number | null>(null);
  const [note, setNote] = useState('');
  const markTimer = useRef<ReturnType<typeof setTimeout>>();
  useEffect(() => () => clearTimeout(markTimer.current), []);

  const [mac, setMac] = useState(false);
  const [systemAudio, setSystemAudio] = useState(true);
  useEffect(() => {
    setMac(deviceKindNow() === 'mac');
    setSystemAudio(hearsSystemAudioNow());
  }, []);
  const wording = useMemo(() => consentWordingFor(deviceRegion(), false), []);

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

  const latestLine = transcripts.length ? transcripts[transcripts.length - 1].text : '';
  const hearing = selectedLanguage === 'auto' ? 'auto' : languageName(selectedLanguage);
  const saving = SAVING_STATES.has(status);
  const running = isRecording && !isPaused && !saving;
  const interrupted = session.interruptedAt !== null;

  const markLabel =
    justMarkedAt !== null
      ? `Marked at ${formatClock(justMarkedAt)}`
      : session.markers.length
        ? `${session.markers.length} marked`
        : 'Mark this moment';

  const addNote = () => {
    if (!note.trim()) return;
    recordingSession.addNote(seconds, note.trim());
    setNote('');
  };

  // After Stop: a screen about finishing, not a frozen recording screen.
  if (saving) {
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

  return (
    <div className="relative flex min-h-0 flex-1 flex-col items-center justify-center gap-[26px] overflow-y-auto bg-surface p-[60px] animate-in fade-in duration-300">
      <div
        className={`flex items-center gap-[9px] font-mono text-[11px] uppercase tracking-[0.14em] ${
          saving || isPaused ? 'text-ink-muted' : 'text-record'
        }`}
      >
        <BlipDot pulsing={running} />
        <span>{saving ? 'Saving' : isPaused ? 'Paused' : 'Recording'} · on device</span>
      </div>
      <div
        role="timer"
        aria-label={`Recorded ${formatClock(seconds)}`}
        className="font-mono text-[86px] leading-none tracking-[-0.04em] tabular-nums text-ink"
      >
        {formatClock(seconds)}
      </div>
      <div className="flex items-center gap-[9px] rounded-full border-[0.5px] border-ink/[0.16] bg-lift/60 px-4 py-2 text-[14px] text-ink-secondary shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
        <Globe aria-hidden className="h-3.5 w-3.5 text-ink-muted" strokeWidth={1.9} />
        <span>
          Hearing <strong className="font-semibold text-ink">{hearing}</strong> ·{' '}
          {systemAudio ? 'room mic + system audio' : 'room mic · put calls on speaker'}
        </span>
      </div>
      <Waveform running={running} variant="desk" />
      <div className="min-h-[58px] max-w-[620px]" aria-live="polite">
        <AnimatePresence mode="wait">
          <motion.p
            key={saving ? 'saving' : isPaused ? 'paused' : latestLine}
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.6 }}
            className="line-clamp-2 text-center font-serif text-[20px] leading-[1.45] text-ink-secondary"
          >
            {saving
              ? 'Saving the recording and the last lines of the transcript.'
              : isPaused
                ? 'Paused — nothing is being written down.'
                : latestLine}
          </motion.p>
        </AnimatePresence>
      </div>
      {!saving && (
        <div className="flex flex-col items-center gap-3">
          <button
            type="button"
            onClick={mark}
            className={`flex items-center gap-[9px] rounded-full border-[0.5px] px-[22px] py-3 text-[14.5px] font-semibold shadow-[inset_0_1px_0_rgba(255,255,255,0.7)] hover:border-ink/40 ${
              justMarkedAt !== null ? 'border-ink bg-ink text-surface' : 'border-ink/[0.18] bg-lift/60 text-ink'
            }`}
          >
            <Bookmark
              aria-hidden
              className="h-3.5 w-3.5"
              strokeWidth={2}
              fill={session.markers.length ? 'currentColor' : 'none'}
            />
            <span>{markLabel}</span>
            {mac && <span className="font-mono text-[10.5px] text-ink-muted">⌘M</span>}
          </button>
          {/* Not in the prototype's recording view: typed notes are part of the outcome,
              and on a keyboard the natural place to take them is here. */}
          <div className="flex h-10 w-[360px] max-w-full items-center rounded-[12px] border-[0.5px] border-ink/[0.16] bg-lift/60 px-3">
            <input
              type="text"
              value={note}
              onChange={(e) => setNote(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') addNote();
              }}
              placeholder={
                session.notes.length
                  ? `${session.notes.length} ${session.notes.length === 1 ? 'note' : 'notes'} · type another`
                  : 'Type a note'
              }
              aria-label="Type a note"
              className="min-w-0 flex-1 bg-transparent text-[14px] text-ink outline-none placeholder:text-ink-muted"
            />
          </div>
        </div>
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
