'use client';

import React from 'react';
import { useImportJob } from '@/contexts/ImportJobContext';

/**
 * The top of the Home list while an import runs (design handoff v5.1): file name, the
 * current step, a bar and Cancel; afterwards the cyan italic "is written up" line.
 * Renders nothing otherwise.
 */
export function ImportProgressRow({ compact = false }: { compact?: boolean }) {
  const { job, doneLine, cancelJob } = useImportJob();

  if (job) {
    return (
      <div role="status" className="animate-[rise_.4s_ease] border-t border-rule py-[14px]">
        <div className="flex items-center gap-3">
          <span className="min-w-0 flex-1">
            <span className={`block truncate font-semibold text-fg ${compact ? 'text-[0.875rem]' : 'text-[0.9375rem]'}`}>
              Importing {job.name}
            </span>
            <span className="mt-[3px] block truncate font-mono text-[0.75rem] text-dim">{job.step}</span>
          </span>
          <button
            type="button"
            onClick={cancelJob}
            // 30 px as drawn; the pseudo-element lifts the hit area to 44.
            className="relative h-[30px] shrink-0 rounded-full border-[0.5px] border-border px-3 text-[0.7812rem] font-semibold text-muted before:absolute before:-inset-y-[7px] before:inset-x-0 hover:text-fg"
          >
            Cancel
          </button>
        </div>
        <div
          role="progressbar"
          aria-label="Import progress"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={job.percent}
          className="mt-2.5 h-[3px] overflow-hidden rounded-full bg-track"
        >
          <div
            className="h-full rounded-full bg-gradient-to-r from-[#FF8A5B] via-[#FF4FA3] to-[#7A4BFF] transition-[width] duration-[600ms] ease-linear motion-reduce:transition-none"
            style={{ width: `${job.percent}%` }}
          />
        </div>
      </div>
    );
  }

  if (doneLine) {
    return (
      <p className="animate-[rise_.4s_ease] border-t border-rule py-[14px] font-serif text-[1rem] italic text-cyan">
        {doneLine}
      </p>
    );
  }
  return null;
}
