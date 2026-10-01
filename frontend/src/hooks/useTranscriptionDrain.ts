'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';

// Stop has been pressed and the backend is still transcribing what was queued.
const DRAIN_STATES = new Set<RecordingStatus>([RecordingStatus.STOPPING, RecordingStatus.PROCESSING_TRANSCRIPTS]);
// The whole stop flow. Progress is kept across it and cleared once it is over.
const STOP_FLOW_STATES = new Set<RecordingStatus>([...DRAIN_STATES, RecordingStatus.SAVING]);

interface TranscriptionProgressPayload {
  chunks_completed: number;
  chunks_queued: number;
  avg_chunk_ms?: number | null;
  chunks_skipped?: number;
}

interface TranscriptionQueueCompletePayload {
  total_chunks: number;
}

interface SkipResult {
  pending_chunks: number;
  audio_saved: boolean;
}

// The backend gave up on the rest because no chunk had finished for minutes; same facts as a skip.
type TranscriptionDrainStalledPayload = SkipResult;

/** Says what happens to the speech that was left untranscribed. */
function notifySkipped({ pending_chunks, audio_saved }: SkipResult, title = 'Skipped') {
  if (pending_chunks <= 0) return;
  toast.info(`${title} ${pending_chunks} untranscribed ${pending_chunks === 1 ? 'segment' : 'segments'}`, {
    description: audio_saved
      ? 'Re-transcribe the recording from the meeting to fill them in.'
      : "The audio was not kept, so they can't be recovered.",
    duration: 8000,
  });
}

export interface TranscriptionDrain {
  /** True while Stop is waiting on the transcription queue. */
  active: boolean;
  /** Chunks transcribed so far; null until the backend has reported any. */
  completed: number | null;
  total: number;
  /** Seconds until the queue is empty, once a chunk's speed is known. */
  etaSeconds: number | null;
  skipping: boolean;
  skip: () => Promise<void>;
}

/**
 * How far the transcription queue has drained after Stop, and a way to give up on
 * the rest.
 *
 * Listens for as long as the calling component is mounted, not only once Stop has
 * been pressed: `transcription-progress` is the only place `completed` comes from, and
 * the recording screen is mounted during the recording, so by the time Stop is pressed
 * the count is already right. Progress is cleared when the stop flow ends.
 */
export function useTranscriptionDrain(): TranscriptionDrain {
  const { status } = useRecordingState();
  const [completed, setCompleted] = useState<number | null>(null);
  const [total, setTotal] = useState(0);
  const [avgChunkMs, setAvgChunkMs] = useState<number | null>(null);
  const [skipping, setSkipping] = useState(false);
  // A second click lands before the first re-render can disable the button.
  const skippingRef = useRef(false);

  useEffect(() => {
    if (STOP_FLOW_STATES.has(status)) return;
    setCompleted(null);
    setTotal(0);
    setAvgChunkMs(null);
    setSkipping(false);
    skippingRef.current = false;
  }, [status]);

  useEffect(() => {
    // Guards against leaking a listener when cleanup runs before listen() resolves.
    let cancelled = false;
    const unlisteners: Array<() => void> = [];

    const setup = async () => {
      try {
        const fnProgress = await listen<TranscriptionProgressPayload>('transcription-progress', (event) => {
          const { chunks_completed, chunks_queued, avg_chunk_ms } = event.payload;
          setCompleted(chunks_completed);
          setTotal((prev) => Math.max(prev, chunks_queued));
          setAvgChunkMs(typeof avg_chunk_ms === 'number' && avg_chunk_ms > 0 ? avg_chunk_ms : null);
        });
        if (cancelled) { fnProgress(); return; }
        unlisteners.push(fnProgress);

        const fnQueue = await listen<TranscriptionQueueCompletePayload>('transcription-queue-complete', (event) => {
          setTotal((prev) => Math.max(prev, event.payload.total_chunks));
        });
        if (cancelled) { fnQueue(); return; }
        unlisteners.push(fnQueue);

        const fnStalled = await listen<TranscriptionDrainStalledPayload>('transcription-drain-stalled', (event) => {
          notifySkipped(event.payload, 'Gave up on');
        });
        if (cancelled) { fnStalled(); return; }
        unlisteners.push(fnStalled);
      } catch (e) {
        console.error('[useTranscriptionDrain] Failed to set up listeners:', e);
      }
    };

    setup();

    return () => {
      cancelled = true;
      unlisteners.forEach((fn) => fn());
    };
  }, []);

  const skip = useCallback(async () => {
    if (skippingRef.current) return;
    skippingRef.current = true;
    setSkipping(true);
    try {
      notifySkipped(await invoke<SkipResult>('skip_transcription_drain'));
    } catch (error) {
      console.error('[useTranscriptionDrain] Failed to skip transcription:', error);
      toast.error('Could not skip the transcription. It will finish on its own.');
      // Let the button work again: the backend never took the request.
      skippingRef.current = false;
      setSkipping(false);
    }
  }, []);

  // Once every chunk is done there is nothing left to wait for or skip, even though the stop
  // flow (saving the meeting) carries on for a moment.
  const drained = completed !== null && total > 0 && completed >= total;
  const active = DRAIN_STATES.has(status) && !drained;
  const etaSeconds =
    completed !== null && avgChunkMs !== null ? Math.max(0, total - completed) * (avgChunkMs / 1000) : null;

  return { active, completed, total, etaSeconds, skipping, skip };
}
