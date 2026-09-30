'use client';

import React from 'react';
import { ChevronRight } from 'lucide-react';
import { deviceWordNow } from '@/hooks/usePlatform';
import { cn } from '@/lib/utils';
import { ASK_SUGGESTIONS, allSessionsLabel, formatMoment } from './sessionFormat';
import { type AskScope, useSessionAsk } from './useSessionAsk';

/** Where a citation points: a line in a session (not always the one on screen). */
export interface AskCitationTarget {
  meetingId: string;
  lineId: string;
  /** Seconds into that session's recording. */
  t: number;
}

const eyebrow = 'font-mono text-eyebrow uppercase text-ink-muted';
// The ::after widens the hit area to 44 px without changing the look.
const hitArea = "relative after:absolute after:inset-x-0 after:-inset-y-1 after:content-['']";

function ScopeSegment({
  scope,
  sessionCount,
  onChange,
}: {
  scope: AskScope;
  sessionCount: number;
  onChange: (scope: AskScope) => void;
}) {
  const options: [AskScope, string][] = [
    ['session', 'This session'],
    ['all', allSessionsLabel(sessionCount)],
  ];
  return (
    <div
      role="radiogroup"
      aria-label="What to ask about"
      className="flex w-fit gap-[3px] rounded-[12px] border-[0.5px] border-ink/[0.14] bg-surface/90 p-[3px] shadow-[inset_0_0.5px_0_rgba(255,255,255,0.8)]"
    >
      {options.map(([key, label]) => (
        <button
          key={key}
          type="button"
          role="radio"
          aria-checked={scope === key}
          onClick={() => onChange(key)}
          className={cn(
            'press rounded-[9px] px-4 py-[7px] text-[13px] font-semibold',
            hitArea,
            scope === key ? 'bg-paper text-ink shadow-[0_1px_2px_rgba(32,31,27,0.12)]' : 'text-ink-secondary',
          )}
        >
          {label}
        </button>
      ))}
    </div>
  );
}

/**
 * The Ask tab: one question at a time, answered by the on-device model from
 * this session or from every kept one, with the lines it rests on. Only the
 * latest question and answer are kept. `sessionCount` is the number of kept
 * sessions ("All 24 sessions"); the "All" scope is left out when
 * `allScopeAvailable` is false. Opening a citation is the screen's job.
 */
export function SessionAsk({
  meetingId,
  sessionCount,
  allScopeAvailable,
  onOpenCitation,
  variant = 'toolbar',
  showReturnHint = false,
  language,
}: {
  meetingId: string;
  sessionCount: number;
  allScopeAvailable: boolean;
  onOpenCitation: (citation: AskCitationTarget) => void;
  variant?: 'toolbar' | 'phone';
  /** Shows "↩" in the field (Mac). */
  showReturnHint?: boolean;
  /** Overrides the language the answer is written in; left out, Rust chooses it. */
  language?: string;
}) {
  const ask = useSessionAsk({ meetingId, language });
  const phone = variant === 'phone';
  const suggestions = ASK_SUGGESTIONS[ask.scope];
  const citations = ask.answer?.found ? ask.answer.citations : [];

  return (
    <div className="animate-fade">
      {allScopeAvailable && <ScopeSegment scope={ask.scope} sessionCount={sessionCount} onChange={ask.setScope} />}

      {ask.status !== 'idle' && (
        <h2
          className={`mt-[26px] font-bold leading-[1.2] tracking-[-0.028em] text-ink ${phone ? 'text-[22px]' : 'text-[26px]'}`}
        >
          {ask.question}
        </h2>
      )}

      {ask.status === 'loading' && (
        <div role="status" className="mt-3.5 flex items-center gap-3 text-[14px] text-ink-secondary">
          <span
            aria-hidden
            className="h-3.5 w-3.5 shrink-0 animate-spinner rounded-full border-[2.2px] border-accent border-r-transparent"
          />
          Reading the transcript…
        </div>
      )}

      {ask.status === 'error' && (
        <div role="alert" className="mt-3.5">
          <p className="text-[14.5px] leading-[1.5] text-ink-secondary">{ask.error}</p>
          <button
            type="button"
            onClick={ask.retry}
            className={cn(
              'press mt-3 rounded-button border-[1.5px] border-hairline px-[18px] py-2.5 text-[14px] font-semibold text-ink hover:border-ink-muted',
              hitArea,
            )}
          >
            Retry
          </button>
        </div>
      )}

      {ask.status === 'answered' && ask.answer && (
        <div aria-live="polite">
          <p className="mt-3.5 font-serif text-[20px] leading-[1.55] text-ink-secondary">{ask.answer.answer}</p>
          {citations.length > 0 && (
            <>
              <div className={`${eyebrow} pb-1 pt-7`}>Where it comes from</div>
              {citations.map((c) => (
                <button
                  key={`${c.meetingId}:${c.lineId}`}
                  type="button"
                  onClick={() => onOpenCitation({ meetingId: c.meetingId, lineId: c.lineId, t: c.t })}
                  className="flex min-h-[44px] w-full items-start gap-3.5 border-t border-hairline py-3.5 text-left hover:bg-surface/70"
                >
                  <span className="shrink-0 pt-[3px] font-mono text-[11.5px] text-ink-muted">{formatMoment(c.t)}</span>
                  <span className="min-w-0 flex-1">
                    <span className="block text-[16.5px] leading-[1.45] text-ink">“{c.text}”</span>
                    {ask.scope === 'all' && (
                      <span className="mt-1 block font-mono text-meta uppercase text-ink-muted">{c.meetingTitle}</span>
                    )}
                  </span>
                  <ChevronRight aria-hidden className="mt-[3px] h-[15px] w-[15px] shrink-0 text-ink-muted" strokeWidth={2} />
                </button>
              ))}
            </>
          )}
        </div>
      )}

      {ask.status === 'idle' && (
        <>
          <div className={`${eyebrow} pb-2.5 pt-7`}>Try</div>
          <div className="flex flex-wrap gap-2">
            {suggestions.map((q) => (
              <button
                key={q}
                type="button"
                onClick={() => ask.submit(q)}
                className={cn(
                  'press rounded-full border-[1.5px] border-hairline px-3.5 py-2 text-left text-[14px] font-medium text-ink hover:border-ink-muted',
                  hitArea,
                )}
              >
                {q}
              </button>
            ))}
          </div>
        </>
      )}

      <div className="mt-[22px] flex h-[46px] items-center gap-[9px] rounded-[13px] border-[0.5px] border-ink/[0.16] bg-lift/70 px-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
        <input
          type="text"
          value={ask.draft}
          onChange={(e) => ask.setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.nativeEvent.isComposing) ask.submit(ask.draft);
          }}
          placeholder="Ask about your meetings"
          aria-label="Ask about your meetings"
          className="min-w-0 flex-1 bg-transparent text-[15px] text-ink outline-none placeholder:text-ink-muted"
        />
        {showReturnHint && <span className="font-mono text-[10.5px] text-ink-muted">↩</span>}
      </div>
      <p className="mt-3 text-[13px] leading-[1.5] text-ink-muted">
        Answered by the model on this {deviceWordNow()}. It only reads sessions you still keep.
      </p>
    </div>
  );
}
