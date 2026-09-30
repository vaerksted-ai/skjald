'use client';

import React from 'react';
import { Check, X } from 'lucide-react';
import { deviceWordNow, useIsIOSPhone } from '@/hooks/usePlatform';
import { formatDurationMinutes } from '@/lib/timeline';
import { processingNoteText, type ProcessingStep, type StepState } from '@/lib/processing';

export type { ProcessingStep, StepState };

function StepIcon({ state }: { state: StepState }) {
  return (
    <span aria-hidden className="flex h-[15px] w-[15px] shrink-0 items-center justify-center">
      {state === 'done' && <Check className="h-[15px] w-[15px] text-accent" strokeWidth={2.4} />}
      {state === 'failed' && <X className="h-[15px] w-[15px] text-signal" strokeWidth={3} />}
      {state === 'busy' && (
        <span className="h-[15px] w-[15px] animate-spinner rounded-full border-[2.4px] border-accent border-r-transparent" />
      )}
      {state === 'wait' && <span className="h-[15px] w-[15px] rounded-full border-[2.4px] border-line-stronger" />}
    </span>
  );
}

/** The line under the steps, from the device's own speed (see `processingNoteText`). */
export function processingNote(estimateSeconds: number, imported = false, durationSeconds = 0): string {
  return processingNoteText(deviceWordNow(), estimateSeconds, imported, durationSeconds);
}

export const primaryButton =
  'min-h-11 rounded-button bg-ink px-5 py-[13px] text-[14.5px] font-semibold text-paper transition-colors hover:bg-ink-hover disabled:opacity-40';
export const secondaryButton =
  'min-h-11 rounded-button border-[1.5px] border-hairline bg-transparent px-[18px] py-3 text-[14.5px] font-semibold text-ink transition-colors hover:border-ink-muted hover:bg-surface';

/**
 * Processing (design handoff v4): the saved length, the session title, three
 * steps, the estimate, and "See the outcome". The same content on the phone,
 * iPad and Mac; only the padding and the title size change. Used while the
 * recording is still being saved and on the /processing page once it has an id.
 */
export function IosProcessingView({
  savedSeconds,
  title,
  steps,
  note,
  onSeeOutcome,
  secondaryAction,
}: {
  savedSeconds: number;
  title: string;
  steps: ProcessingStep[];
  note: string;
  /** Absent while the recording is still being saved. */
  onSeeOutcome?: () => void;
  secondaryAction?: { label: string; onClick: () => void; hint?: string };
}) {
  const phone = useIsIOSPhone();
  return (
    <div
      className={`flex h-full w-full flex-1 animate-fade flex-col items-center justify-center overflow-y-auto ${
        phone ? 'px-5 py-7' : 'p-[60px]'
      }`}
      style={
        phone
          ? {
              paddingTop: 'calc(env(safe-area-inset-top) + 28px)',
              paddingBottom: 'calc(env(safe-area-inset-bottom) + 28px)',
            }
          : undefined
      }
    >
      <div className="flex w-full max-w-[560px] flex-col gap-6">
        <div className="font-mono text-eyebrow uppercase text-ink-muted">
          Saved · {formatDurationMinutes(savedSeconds)}
        </div>
        <h1 className={`text-pretty text-ink ${phone ? 'text-session-title-phone' : 'text-session-title'}`}>{title}</h1>
        <ol className="flex flex-col" aria-label="Progress">
          {steps.map((step, i) => (
            <li
              key={step.label}
              className={`flex items-center gap-3 border-t border-hairline py-3.5 ${i === steps.length - 1 ? 'border-b' : ''}`}
            >
              <StepIcon state={step.state} />
              <span
                className={`text-[16px] ${step.state === 'wait' ? 'text-ink-muted' : step.state === 'failed' ? 'text-signal' : 'text-ink'}`}
              >
                {step.label}
              </span>
              {step.meta && <span className="ml-auto pl-3 text-right font-mono text-meta text-ink-muted">{step.meta}</span>}
            </li>
          ))}
        </ol>
        <p aria-live="polite" className="text-pretty font-serif text-[18px] leading-[1.5] text-ink-secondary">
          {note}
        </p>
        <div className="flex flex-wrap gap-2.5">
          <button type="button" onClick={onSeeOutcome} disabled={!onSeeOutcome} className={primaryButton}>
            See the outcome
          </button>
          {secondaryAction && (
            <button
              type="button"
              onClick={secondaryAction.onClick}
              title={secondaryAction.hint}
              className={secondaryButton}
            >
              {secondaryAction.label}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
