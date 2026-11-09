'use client';

import React from 'react';
import type { RecordingNotice } from '@/lib/recordingNotices';

/**
 * A recovery state on the recording screen (design handoff v5.1, "Recovery states"): what
 * happened, what was kept, what to do. The same glass card as the call and battery notice,
 * with its label and title, and one or two buttons.
 */
export function RecordingHealthNotice({
  notice,
  onPrimary,
  onSecondary,
}: {
  notice: RecordingNotice | null;
  onPrimary: () => void;
  onSecondary: () => void;
}) {
  if (!notice) return null;
  return (
    <section
      role="alert"
      aria-label={notice.tag}
      className="mx-7 mb-4 animate-rise rounded-[20px] border-[0.5px] border-on-sunset/35 bg-on-sunset/[0.14] px-[18px] py-4 on-sunset-glass motion-safe:[animation-duration:.3s]"
    >
      <div className="font-mono text-eyebrow uppercase tracking-[0.1em] text-on-sunset/90">{notice.tag}</div>
      <div className="mt-1 text-[1.0625rem] font-bold">{notice.title}</div>
      <p className="mt-1 text-[0.875rem] leading-[1.45] [text-wrap:pretty]">{notice.body}</p>
      <div className="mt-3 flex flex-wrap gap-2">
        <button
          type="button"
          onClick={onPrimary}
          className="min-h-11 rounded-full bg-on-sunset px-4 text-[0.875rem] font-semibold text-pink"
        >
          {notice.primary}
        </button>
        {notice.secondary && (
          <button
            type="button"
            onClick={onSecondary}
            className="min-h-11 rounded-full border-[0.5px] border-on-sunset/40 bg-on-sunset/[0.14] px-4 text-[0.875rem] font-semibold"
          >
            {notice.secondary}
          </button>
        )}
      </div>
    </section>
  );
}
