'use client';

import React from 'react';
import { deviceWordNow } from '@/hooks/usePlatform';
import { WRITE_UP_LINES, writeUpCaption } from '@/lib/processing';

/** One reel: a dashed ring with a small ring at its hub, turning. */
function Reel({ tone, seconds }: { tone: 'pink' | 'cyan'; seconds: number }) {
  const ring = tone === 'pink' ? 'border-pink' : 'border-cyan';
  return (
    <span
      aria-hidden
      className={`flex h-14 w-14 animate-spin-reel items-center justify-center rounded-full border-2 border-dashed motion-reduce:animate-none ${ring}`}
      style={{ animationDuration: `${seconds}s` }}
    >
      <span className={`h-4 w-4 rounded-full border-2 ${ring}`} />
    </span>
  );
}

/**
 * Writing up (design handoff v5): two reels, pink at 2.6 s and cyan at 1.7 s, joined by a
 * line; under them one italic serif line and the length of the meeting. No checklist. Under
 * Reduce Motion the reels stand still and the words carry it.
 */
export function Reels({
  line,
  length,
  large = false,
  text: textOverride,
  cloud = false,
  children,
}: {
  /** Index into `WRITE_UP_LINES`. */
  line: number;
  /** The meeting's length as a clock ("48:12"). */
  length: string;
  /** iPad and Mac: the line is 30 px instead of 26. */
  large?: boolean;
  /** Replaces the italic line (the cloud stages). */
  text?: string;
  /** The caption says "in the cloud" instead of the device. */
  cloud?: boolean;
  /** Under the caption: a way out (skip, write it again). */
  children?: React.ReactNode;
}) {
  const text = WRITE_UP_LINES[Math.min(Math.max(line, 0), WRITE_UP_LINES.length - 1)];
  return (
    <div
      className="flex h-full w-full flex-1 animate-fade flex-col items-center justify-center gap-6 p-10"
      style={{ paddingTop: 'calc(env(safe-area-inset-top) + 40px)', paddingBottom: 'calc(env(safe-area-inset-bottom) + 40px)' }}
    >
      <div className="flex items-center gap-[26px]">
        <Reel tone="pink" seconds={2.6} />
        <span aria-hidden className="h-0.5 w-16 bg-hairline" />
        <Reel tone="cyan" seconds={1.7} />
      </div>
      <p
        role="status"
        aria-live="polite"
        className={`min-h-[76px] text-center font-serif italic leading-[1.4] text-fg [text-wrap:pretty] ${
          large ? 'text-[1.875rem]' : 'text-[1.625rem]'
        }`}
      >
        {textOverride ?? text}
      </p>
      <p className="font-mono text-eyebrow uppercase tracking-[0.1em] text-dim">{cloud ? `${length} · in the cloud` : writeUpCaption(length, deviceWordNow())}</p>
      {children}
    </div>
  );
}

/** A quiet text button under the caption. */
export function ReelsAction({ label, onClick, hint }: { label: string; onClick: () => void; hint?: string }) {
  return (
    <button
      type="button"
      onClick={onClick}
      title={hint}
      className="glass min-h-11 px-5 text-[0.9375rem] font-semibold text-fg transition-colors"
    >
      {label}
    </button>
  );
}
