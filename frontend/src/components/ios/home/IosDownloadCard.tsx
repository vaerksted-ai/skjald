'use client';

import React from 'react';

interface IosDownloadCardProps {
  percent: number;
  /** Opens the model settings. Without it the card only reports (the empty desk Home). */
  onOpen?: () => void;
  className?: string;
}

const CARD =
  'block w-full rounded-card border-[0.5px] border-ink/[0.14] bg-surface/[0.66] p-4 text-left shadow-[inset_0_1px_0_rgba(255,255,255,0.8)]';

/** "Speech model downloading" card (design handoff §1). Recording never waits for it. */
export function IosDownloadCard({ percent, onOpen, className = '' }: IosDownloadCardProps) {
  const body = (
    <>
      <div className="flex items-center justify-between gap-2.5">
        <span className="text-[0.9062rem] font-semibold text-ink">Speech model downloading</span>
        <span className="font-mono text-[0.75rem] tabular-nums text-ink-muted">{percent}%</span>
      </div>
      <div
        className="mt-[9px] h-[5px] overflow-hidden rounded-full bg-hairline"
        role="progressbar"
        aria-label="Speech model download"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
      >
        <div
          className="h-[5px] rounded-full bg-ink transition-[width] ease-out [transition-duration:400ms]"
          style={{ width: `${percent}%` }}
        />
      </div>
      <div className="mt-2.5 text-[0.8438rem] leading-[1.45] text-ink-secondary [text-wrap:pretty]">
        You can record now. Transcripts are written the moment the model is in place.
      </div>
    </>
  );

  if (!onOpen) {
    return (
      <div role="status" className={`${CARD} ${className}`}>
        {body}
      </div>
    );
  }

  return (
    <button
      type="button"
      onClick={onOpen}
      className={`${CARD} press transition-colors hover:border-ink/[0.28] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring ${className}`}
    >
      {body}
    </button>
  );
}
