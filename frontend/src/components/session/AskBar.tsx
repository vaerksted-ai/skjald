'use client';

import React, { useEffect, useState } from 'react';
import { ArrowUp } from 'lucide-react';
import { deviceWordNow } from '@/hooks/usePlatform';
import { configService } from '@/services/configService';
import { cn } from '@/lib/utils';
import { TYPE_MS, askDisclosure, askPlaceholder, typewriterSlice, typewriterSteps } from './askState';
import { formatMoment } from './sessionFormat';
import { useSessionAsk } from './useSessionAsk';

/** Where a citation points: a line in a session (not always the one on screen). */
export interface AskCitationTarget {
  meetingId: string;
  lineId: string;
  /** Seconds into that session's recording. */
  t: number;
}

function prefersReducedMotion(): boolean {
  return typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true;
}

/** `text` typed out at 2 characters per 18 ms; under Reduce Motion it is there at once. */
function useTypewriter(text: string): string {
  const [ticks, setTicks] = useState(0);
  const steps = typewriterSteps(text);
  useEffect(() => {
    if (prefersReducedMotion()) {
      setTicks(steps);
      return;
    }
    setTicks(0);
    const timer = setInterval(() => {
      setTicks((n) => {
        if (n + 1 >= steps) clearInterval(timer);
        return n + 1;
      });
    }, TYPE_MS);
    return () => clearInterval(timer);
  }, [text, steps]);
  return typewriterSlice(text, ticks);
}

function TypedAnswer({ text, desk }: { text: string; desk: boolean }) {
  const shown = useTypewriter(text);
  return (
    <>
      {/* The full answer is what a screen reader gets; the typing is only for the eyes. */}
      <p className="sr-only" aria-live="polite">
        {text}
      </p>
      <p
        aria-hidden
        className={cn('mt-2 min-h-[52px] font-serif leading-[1.5] text-fg', desk ? 'text-[1.1875rem]' : 'text-[1.0625rem]')}
      >
        {shown}
      </p>
    </>
  );
}

const chip =
  'press relative rounded-full border-[0.5px] border-fg/20 px-[11px] py-1.5 font-mono text-[0.75rem] text-fg after:absolute after:-inset-y-2 after:inset-x-0 after:content-[""] hover:border-cyan hover:text-cyan';

/**
 * Ask (design handoff v5): a glass bar at the foot of every tab, and above it the
 * answer as a glass card that types itself out, with a timestamp chip for each
 * line it rests on. A chip opens the transcript at that line. Answered by the model
 * configured for outcomes; when that is a cloud provider the bar says the question
 * and the lines it reads leave the device. Only the latest question is kept.
 */
export function AskBar({
  meetingId,
  desk,
  language,
  onOpenCitation,
}: {
  /** The session to ask about; `null` asks across every kept session. */
  meetingId: string | null;
  desk: boolean;
  /** Overrides the language the answer is written in; left out, Rust chooses it. */
  language?: string;
  onOpenCitation: (citation: AskCitationTarget) => void;
}) {
  const ask = useSessionAsk({ meetingId, language });
  const [disclosure, setDisclosure] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    configService
      .getModelConfig()
      .then((config) => {
        if (!cancelled) setDisclosure(askDisclosure(config?.provider, deviceWordNow()));
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  const citations = ask.answer?.found ? ask.answer.citations : [];
  const hasCard = ask.status !== 'idle';

  return (
    <div
      className={cn(
        'scroll-edge-bottom pointer-events-none absolute inset-x-0 bottom-0 z-[25] pt-10',
        desk ? 'px-10 pb-[30px]' : 'px-5',
      )}
      style={desk ? undefined : { paddingBottom: 'calc(var(--ios-safe-bottom, env(safe-area-inset-bottom)) + 14px)' }}
    >
      <div className={cn('mx-auto', desk && 'max-w-[640px]')}>
        {hasCard && (
          <div className="glass-sheet pointer-events-auto mb-2.5 animate-rise rounded-[22px] px-5 py-[18px]">
            <div className="font-mono text-[0.75rem] uppercase tracking-[0.1em] text-cyan">{ask.question}</div>

            {ask.status === 'loading' && (
              <p role="status" className="mt-2 min-h-[52px] font-serif text-[1.0625rem] italic leading-[1.5] text-ink-muted">
                Reading the transcript…
              </p>
            )}

            {ask.status === 'error' && (
              <div role="alert" className="mt-2">
                <p className="text-[0.9062rem] leading-[1.5] text-lede">{ask.error}</p>
                <button type="button" onClick={ask.retry} className={cn(chip, 'mt-3 font-sans text-[0.8125rem] font-semibold')}>
                  Retry
                </button>
              </div>
            )}

            {ask.status === 'answered' && ask.answer && <TypedAnswer text={ask.answer.answer} desk={desk} />}

            <div className="mt-3 flex flex-wrap items-center gap-1.5">
              {citations.map((c) => (
                <button
                  key={`${c.meetingId}:${c.lineId}`}
                  type="button"
                  onClick={() => onOpenCitation({ meetingId: c.meetingId, lineId: c.lineId, t: c.t })}
                  aria-label={`Open the transcript at ${formatMoment(c.t)}`}
                  className={chip}
                >
                  {formatMoment(c.t)}
                </button>
              ))}
              <button
                type="button"
                onClick={ask.close}
                className="relative ml-auto px-1 text-[0.8125rem] text-dim after:absolute after:-inset-2 after:content-[''] hover:text-fg"
              >
                Close
              </button>
            </div>
          </div>
        )}

        {disclosure && (
          <p className="pointer-events-auto mb-2 px-4 text-[0.7812rem] leading-[1.4] text-pink">{disclosure}</p>
        )}

        <div className="glass pointer-events-auto flex min-h-[54px] items-center gap-2.5 pl-[18px] pr-2">
          <input
            type="text"
            value={ask.draft}
            onChange={(e) => ask.setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.nativeEvent.isComposing) ask.submit(ask.draft);
            }}
            placeholder={askPlaceholder(ask.status === 'answered', meetingId === null)}
            aria-label={meetingId === null ? 'Ask all your meetings' : 'Ask this meeting'}
            className="min-w-0 flex-1 bg-transparent text-[length:min(0.9688rem,22px)] text-fg outline-none placeholder:text-dim"
          />
          <button
            type="button"
            onClick={() => ask.submit(ask.draft)}
            aria-label="Ask"
            disabled={ask.status === 'loading' || !ask.draft.trim()}
            className="press relative flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-sunset-deep text-on-sunset transition-opacity after:absolute after:-inset-0.5 after:content-[''] disabled:opacity-40"
          >
            <ArrowUp aria-hidden className="h-4 w-4" strokeWidth={2.2} />
          </button>
        </div>
      </div>
    </div>
  );
}
