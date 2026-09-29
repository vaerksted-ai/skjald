'use client';

import React from 'react';

interface IosDownloadCardProps {
  percent: number;
  onOpen: () => void;
  className?: string;
}

/** "Speech model downloading" card (design handoff §1). Recording never waits for it. */
export function IosDownloadCard({ percent, onOpen, className = '' }: IosDownloadCardProps) {
  return (
    <button
      type="button"
      onClick={onOpen}
      className={`block w-full rounded-field border border-hairline bg-surface-raised px-[15px] py-[13px] text-left transition-colors active:border-ink-muted ${className}`}
    >
      <div className="flex items-center justify-between gap-2.5">
        <span className="text-[14.5px] font-semibold text-ink">Speech model downloading</span>
        <span className="font-mono text-[11px] text-ink-muted">{percent}%</span>
      </div>
      <div
        className="mt-[9px] h-1 overflow-hidden rounded-full bg-hairline"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
      >
        <div
          className="h-1 rounded-full bg-ink transition-[width] ease-out [transition-duration:400ms]"
          style={{ width: `${percent}%` }}
        />
      </div>
      <div className="mt-2 text-[14px] leading-[1.45] text-ink-secondary">
        You can record now. Transcripts are written the moment the model is in place.
      </div>
    </button>
  );
}
