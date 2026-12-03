import React, { useEffect, useRef, useState } from 'react';
import { Mic, Check } from 'lucide-react';
import { OWN_VOICE_COPY, OWN_VOICE_SECONDS, ownVoicePrompt } from '@/lib/ownVoice';
import { ownVoiceService } from '@/services/ownVoiceService';
import { PRIMARY_BUTTON, SECONDARY_BUTTON } from './styles';

type Phase = 'idle' | 'listening' | 'saving' | 'done';

/**
 * The prompt, a Start button, a countdown while the core listens, and the result. Used by the first-run
 * screen and by Settings. `onDone` fires once a voice print is saved.
 */
export function OwnVoiceRecorder({ onDone, startLabel }: { onDone?: () => void; startLabel?: string }) {
  const [phase, setPhase] = useState<Phase>('idle');
  const [left, setLeft] = useState(OWN_VOICE_SECONDS);
  const [error, setError] = useState<string | null>(null);
  const timer = useRef<ReturnType<typeof setInterval> | null>(null);

  useEffect(() => () => void (timer.current && clearInterval(timer.current)), []);

  const start = async () => {
    setError(null);
    setLeft(OWN_VOICE_SECONDS);
    setPhase('listening');
    timer.current = setInterval(() => setLeft((s) => Math.max(0, s - 1)), 1000);
    try {
      const saving = ownVoiceService.record(OWN_VOICE_SECONDS);
      await saving;
      setPhase('saving');
      setPhase('done');
      onDone?.();
    } catch (e) {
      setError(typeof e === 'string' ? e : e instanceof Error ? e.message : 'The recording failed.');
      setPhase('idle');
    } finally {
      if (timer.current) clearInterval(timer.current);
    }
  };

  const busy = phase === 'listening' || phase === 'saving';
  return (
    <div className="flex w-full flex-col gap-4">
      <blockquote className="glass !rounded-card px-4 py-4 text-[1.0625rem] leading-[1.55] text-fg">{ownVoicePrompt()}</blockquote>
      <div aria-live="polite" className="min-h-6 text-[0.9375rem] text-lede">
        {phase === 'listening' && (
          <span className="inline-flex items-center gap-2 text-pink">
            <Mic aria-hidden className="h-4 w-4" />
            {OWN_VOICE_COPY.listening} ({left}s)
          </span>
        )}
        {phase === 'done' && (
          <span className="inline-flex items-center gap-2 text-cyan">
            <Check aria-hidden className="h-4 w-4" />
            {OWN_VOICE_COPY.done}
          </span>
        )}
        {error && <span className="text-pink">{error}</span>}
      </div>
      <button
        type="button"
        onClick={() => void start()}
        disabled={busy}
        aria-busy={busy}
        className={phase === 'done' ? SECONDARY_BUTTON : PRIMARY_BUTTON}
      >
        {phase === 'done' ? OWN_VOICE_COPY.again : (startLabel ?? OWN_VOICE_COPY.start)}
      </button>
    </div>
  );
}
