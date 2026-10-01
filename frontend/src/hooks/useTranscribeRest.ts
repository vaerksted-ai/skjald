import { useCallback, useEffect, useRef, useState } from 'react';
import { useConfig } from '@/contexts/ConfigContext';
import { processingService, watchTranscribeRest, type RestProgress } from '@/services/processingService';

export type RestPhase = 'idle' | 'running' | 'done' | 'error';

// A function, so a check after an await is not narrowed by one before it.
const isRunning = (phase: { current: RestPhase }) => phase.current === 'running';

/**
 * "Transcribe the rest" of a session whose transcript stops early: only the
 * audio after the last line is transcribed and the lines are appended. Follows
 * the core's progress, completion and error events; `onDone` runs once when the
 * rest is in.
 */
export function useTranscribeRest(meetingId: string, onDone: () => void) {
  const { selectedLanguage, transcriptModelConfig } = useConfig();
  const [phase, setPhase] = useState<RestPhase>('idle');
  const [progress, setProgress] = useState<RestProgress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;
  const phaseRef = useRef<RestPhase>('idle');
  const move = useCallback((next: RestPhase) => {
    phaseRef.current = next;
    setPhase(next);
  }, []);

  useEffect(
    () =>
      watchTranscribeRest(meetingId, {
        onProgress: (p) => {
          if (isRunning(phaseRef)) setProgress(p);
        },
        onComplete: () => {
          if (!isRunning(phaseRef)) return;
          move('done');
          onDoneRef.current();
        },
        onError: (message) => {
          if (!isRunning(phaseRef)) return;
          setError(message);
          move('error');
        },
      }),
    [meetingId, move],
  );

  const start = useCallback(async () => {
    if (isRunning(phaseRef)) return;
    setError(null);
    setProgress(null);
    move('running');
    // Parakeet picks the language itself, as the import screen does.
    const language = transcriptModelConfig.provider === 'parakeet' || selectedLanguage === 'auto' ? null : selectedLanguage;
    try {
      await processingService.transcribeRest(meetingId, language);
    } catch (e) {
      if (!isRunning(phaseRef)) return;
      setError(typeof e === 'string' ? e : e instanceof Error ? e.message : String(e));
      move('error');
    }
  }, [meetingId, selectedLanguage, transcriptModelConfig.provider, move]);

  return { phase, progress, error, start };
}
