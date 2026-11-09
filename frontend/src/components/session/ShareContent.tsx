'use client';

import React from 'react';
import { useRouter } from 'next/navigation';
import { useShare } from './useShare';

const focusRing = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-cyan';

/** Send's surface: the popover and the sheet. `.glass-sheet` handles Reduce Transparency itself. */
export const shareSurface = 'glass-sheet text-fg outline-none';

/** The attribute the popover looks for to move focus to the first row (⌘E). */
export const SHARE_FIRST_ATTR = 'data-share-first';

const rowClass = `press relative flex min-h-11 w-full items-center gap-2.5 rounded-[14px] px-3 py-[11px] text-left text-[0.9062rem] font-semibold text-fg transition-colors hover:bg-hover active:bg-hover ${focusRing}`;

/**
 * What Send holds (design handoff v5), the same on the iPad/Mac popover and the
 * iPhone sheet: Mail, the person's own destinations by name, PDF, Word and Copy.
 * One tap sends and closes; the answer arrives as a toast. Notion and Slack are
 * not built in: they show up here only as webhook destinations the person named
 * so, and otherwise the last row links to where destinations are added.
 * `onDone` closes the surface (also when a link inside it leaves for Settings).
 */
export function ShareContent({
  meetingId,
  sendTo = null,
  onDone,
}: {
  meetingId: string;
  /** Sends straight to this destination on opening (⌘↩). */
  sendTo?: string | null;
  onDone: () => void;
}) {
  const router = useRouter();
  const { rows, addDestination, press } = useShare({ meetingId, sendTo, onSent: onDone });

  return (
    <div role="group" aria-label="Send to" className="flex flex-col">
      {rows === null && <div className="px-3 py-3 text-[0.8125rem] text-dim">One moment…</div>}
      {rows?.map((row, i) => (
        <button
          key={row.key}
          type="button"
          onClick={() => press(row)}
          {...(i === 0 ? { [SHARE_FIRST_ATTR]: '' } : {})}
          className={rowClass}
        >
          <span className="min-w-0 flex-1 truncate">{row.label}</span>
          {row.sub && (
            <span className="max-w-[45%] truncate font-mono text-[0.75rem] tracking-[0.06em] text-dim">{row.sub}</span>
          )}
        </button>
      ))}
      {addDestination && (
        <button
          type="button"
          onClick={() => {
            onDone();
            router.push('/settings/destinations');
          }}
          className={`${rowClass} text-cyan`}
        >
          <span className="flex-1">Add a destination</span>
        </button>
      )}
    </div>
  );
}
