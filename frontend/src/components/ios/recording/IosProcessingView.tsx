'use client';

import React from 'react';
import { Check, X } from 'lucide-react';
import { formatClock } from './recordingUi';

export type StepState = 'done' | 'busy' | 'wait' | 'failed';

export interface ProcessingStep {
  label: string;
  meta?: string;
  state: StepState;
}

function StepIcon({ state }: { state: StepState }) {
  return (
    <span aria-hidden className="flex h-[15px] w-[15px] shrink-0 items-center justify-center">
      {state === 'done' && <Check className="h-[15px] w-[15px] text-accent" strokeWidth={3} />}
      {state === 'failed' && <X className="h-[15px] w-[15px] text-record" strokeWidth={3} />}
      {state === 'busy' && (
        <span className="h-[15px] w-[15px] animate-spin rounded-full border-[2.4px] border-accent border-r-transparent motion-reduce:animate-none" />
      )}
      {state === 'wait' && <span className="h-[15px] w-[15px] rounded-full border-[2.4px] border-hairline" />}
    </span>
  );
}

/** "About 2 minutes …" from the device's own speed; the sentence stays fixed. */
export function processingNote(estimateSeconds: number, imported = false, durationSeconds = 0): string {
  const minutes = Math.max(1, Math.round(estimateSeconds / 60));
  const about = `About ${minutes} ${minutes === 1 ? 'minute' : 'minutes'}`;
  const lead = imported
    ? `${about} for ${Math.max(1, Math.round(durationSeconds / 60))} minutes of audio on this phone. `
    : `${about} for a meeting this length on this phone. `;
  return `${lead}You can leave — it finishes with the screen off and no connection, and tells you when the outcome is ready.`;
}

/**
 * Processing (design prototype): the saved length, the session title, three
 * steps, the estimate, and "See the outcome". Used both while the recording is
 * still being saved and on the /processing page once it has an id.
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
  secondaryAction?: { label: string; onClick: () => void };
}) {
  return (
    <div
      className="flex h-full w-full flex-1 animate-rise flex-col px-7 motion-reduce:animate-none"
      style={{
        paddingTop: 'calc(env(safe-area-inset-top) + 18px)',
        paddingBottom: 'calc(env(safe-area-inset-bottom) + 24px)',
      }}
    >
      <div className="font-mono text-meta uppercase tracking-[0.14em] text-ink-muted">
        Saved · {formatClock(savedSeconds)}
      </div>
      <div className="mt-auto flex flex-col gap-[26px]">
        <h1 className="text-[30px] font-bold leading-[1.1] tracking-[-0.03em] text-ink">{title}</h1>
        <ol className="flex flex-col" aria-label="Progress">
          {steps.map((step, i) => (
            <li
              key={step.label}
              className={`flex items-center gap-3 border-t border-hairline py-[13px] ${i === steps.length - 1 ? 'border-b' : ''}`}
            >
              <StepIcon state={step.state} />
              <span
                className={`text-[15px] ${step.state === 'wait' ? 'text-ink-muted' : step.state === 'failed' ? 'text-record' : 'text-ink'}`}
              >
                {step.label}
              </span>
              {step.meta && <span className="ml-auto font-mono text-meta text-ink-muted">{step.meta}</span>}
            </li>
          ))}
        </ol>
        <p className="font-serif text-[17px] leading-normal text-ink-secondary">{note}</p>
      </div>
      {secondaryAction && (
        <button
          type="button"
          onClick={secondaryAction.onClick}
          className="mt-6 min-h-11 rounded-field border-[1.5px] border-hairline p-3.5 text-[15px] font-semibold text-ink active:bg-surface-raised"
        >
          {secondaryAction.label}
        </button>
      )}
      <button
        type="button"
        onClick={onSeeOutcome}
        disabled={!onSeeOutcome}
        className={`${secondaryAction ? 'mt-2.5' : 'mt-9'} rounded-field bg-ink p-[17px] text-[16px] font-semibold text-surface transition-opacity active:opacity-90 disabled:opacity-40`}
      >
        See the outcome
      </button>
    </div>
  );
}
