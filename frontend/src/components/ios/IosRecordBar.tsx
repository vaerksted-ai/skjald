'use client';

import React from 'react';
import { Pause, Play, Square } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { formatDuration } from '@/lib/utils';

/**
 * The iPhone shell's recording control, floating over the bottom of the screen.
 *
 * On desktop these controls live in the sidebar footer, which the phone shell drops -
 * so this is the only way to start, pause or stop a recording on iOS.
 */
export function IosRecordBar() {
  const { handleRecordingToggle } = useSidebar();
  const { isRecording, isPaused, activeDuration } = useRecordingState();
  const { isPausing, isResuming, isStopping, isStartingRecording, pauseRecording, resumeRecording, stopRecording } =
    useGlobalRecordingControls();

  return (
    // Floats over the list with no backdrop: the list's own bottom padding and the
    // pill's shadow are enough (design handoff: left/right 14, bottom 28).
    <div
      className="pointer-events-none absolute inset-x-[14px] z-20 flex justify-center"
      style={{ bottom: 'calc(env(safe-area-inset-bottom) + 28px)' }}
    >
      {isRecording ? (
        <div className="glass pointer-events-auto flex animate-rise items-center gap-3 py-1.5 pl-4 pr-1.5">
          <span
            className={`h-2 w-2 shrink-0 rounded-full ${isPaused ? 'bg-warning' : 'animate-blip bg-signal'}`}
          />
          <span className="font-mono text-[15px] tabular-nums text-ink">
            {formatDuration(Math.floor(activeDuration ?? 0))}
          </span>
          <button
            type="button"
            onClick={isPaused ? resumeRecording : pauseRecording}
            disabled={isPausing || isResuming || isStopping}
            aria-label={isPaused ? 'Resume recording' : 'Pause recording'}
            className="press flex h-11 w-11 items-center justify-center rounded-full text-ink transition-colors hover:bg-surface/90 disabled:opacity-50"
          >
            {isPaused ? <Play className="h-4 w-4" /> : <Pause className="h-4 w-4" />}
          </button>
          <button
            type="button"
            onClick={stopRecording}
            disabled={isStopping || isStartingRecording}
            aria-label="Stop recording"
            className="press flex h-11 w-11 items-center justify-center rounded-full bg-ink text-paper disabled:opacity-50"
          >
            <Square className="h-4 w-4" fill="currentColor" />
          </button>
        </div>
      ) : (
        <button
          type="button"
          onClick={handleRecordingToggle}
          aria-label="Record"
          className="pointer-events-auto flex h-14 w-full max-w-[240px] items-center justify-center gap-[9px] rounded-full bg-ink px-[22px] text-[16px] font-semibold text-paper shadow-[0_10px_28px_rgba(14,13,28,0.3),inset_0_1px_0_rgba(255,255,255,0.25)] transition-[transform,background-color] hover:bg-ink-hover active:scale-[0.97]"
        >
          <span aria-hidden className="h-2.5 w-2.5 rounded-full bg-signal" />
          <span>Record</span>
        </button>
      )}
    </div>
  );
}
