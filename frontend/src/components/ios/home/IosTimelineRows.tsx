'use client';

import React, { useRef } from 'react';
import { motion } from 'framer-motion';
import { ChevronDown } from 'lucide-react';
import type { TimelineSession } from '@/lib/timeline';
import { monthCountLabel } from '@/lib/timeline';

const SWIPE_EASE = [0.2, 0.8, 0.2, 1] as const;
/** Three 64 px actions. */
const ACTIONS_WIDTH = 192;
/** Swipe: horizontal drag > 40 px with < 30 px vertical opens (design handoff). */
const SWIPE_OPEN_DX = 40;
const SWIPE_MAX_DY = 30;
/** Movement under this is a tap. */
const TAP_SLOP = 8;

const rowText = 'block text-[16.5px] font-semibold tracking-[-0.01em]';
const metaText = 'mt-[5px] font-mono text-meta uppercase text-ink-muted';

export function DayHeader({ label }: { label: string }) {
  return <div className="px-5 pb-2 pt-5 font-mono text-eyebrow uppercase text-ink-muted">{label}</div>;
}

export function NowLine({ label }: { label: string }) {
  return (
    <div className="flex items-center gap-2.5 px-5 pb-1.5 pt-2.5" aria-label={label}>
      <span className="font-mono text-[11px] uppercase tracking-[0.12em] text-record">{label}</span>
      <span aria-hidden className="h-px flex-1 bg-record opacity-45" />
    </div>
  );
}

export function MonthHeader({
  label,
  count,
  folded,
  onToggle,
}: {
  label: string;
  count: number;
  folded: boolean;
  onToggle: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onToggle}
      aria-expanded={!folded}
      className="flex w-full items-center gap-2.5 px-5 pb-2 pt-[26px] text-left"
    >
      <span className="text-[19px] font-bold tracking-[-0.02em] text-ink">{label}</span>
      <span className="font-mono text-[11px] uppercase tracking-[0.08em] text-ink-muted">
        {monthCountLabel(count, folded)}
      </span>
      <ChevronDown
        aria-hidden
        className={`ml-auto h-4 w-4 text-ink-muted transition-transform duration-200 ${folded ? '-rotate-90' : ''}`}
        strokeWidth={2}
      />
    </button>
  );
}

/** A calendar event later today. Tap → Recording. Upcoming rows do not swipe. */
export function UpcomingRow({
  title,
  meta,
  last,
  onRecord,
}: {
  title: string;
  meta: string;
  last: boolean;
  onRecord: () => void;
}) {
  return (
    <div className={`border-t border-hairline ${last ? 'border-b' : ''}`}>
      <button
        type="button"
        onClick={onRecord}
        className="block w-full bg-surface px-5 py-[17px] text-left transition-colors active:bg-surface-raised"
      >
        <div className="flex items-center gap-[9px]">
          <span className={`${rowText} min-w-0 flex-1 truncate text-ink-secondary`}>{title}</span>
          <span className="flex shrink-0 items-center gap-1.5 rounded-full border-[1.5px] border-hairline px-3 py-1.5 text-[12.5px] font-semibold text-ink">
            <span aria-hidden className="h-1.5 w-1.5 rounded-full bg-record" />
            Record
          </span>
        </div>
        <div className={metaText}>{meta}</div>
      </button>
    </div>
  );
}

interface SessionRowProps {
  session: TimelineSession;
  meta: string;
  last: boolean;
  /** This row's actions are showing. */
  isOpen: boolean;
  /** Some row's actions are showing (a tap anywhere closes them first). */
  anyOpen: boolean;
  setOpen: (open: boolean) => void;
  onSwiped: () => void;
  onOpenSession: () => void;
  onTag: () => void;
  onSend: () => void;
  onDelete: () => void;
}

/**
 * A recorded session. Swipe left reveals Tag · Send · Delete; the row slides
 * −192 px in 220 ms. Tap while open closes it; drag right closes it.
 */
export function SessionRow({
  session,
  meta,
  last,
  isOpen,
  anyOpen,
  setOpen,
  onSwiped,
  onOpenSession,
  onTag,
  onSend,
  onDelete,
}: SessionRowProps) {
  const start = useRef<{ x: number; y: number } | null>(null);

  const onPointerDown = (e: React.PointerEvent) => {
    start.current = { x: e.clientX, y: e.clientY };
  };
  const onPointerUp = (e: React.PointerEvent) => {
    const from = start.current;
    start.current = null;
    if (!from) return;
    const dx = e.clientX - from.x;
    const dy = e.clientY - from.y;
    if (dx < -SWIPE_OPEN_DX && Math.abs(dy) < SWIPE_MAX_DY) {
      setOpen(true);
      onSwiped();
    } else if (dx > SWIPE_OPEN_DX) {
      setOpen(false);
    } else if (Math.abs(dx) < TAP_SLOP && Math.abs(dy) < TAP_SLOP) {
      if (anyOpen) setOpen(false);
      else onOpenSession();
    }
  };

  const action = 'w-16 text-[13px] font-semibold';

  return (
    <div className={`relative overflow-hidden border-t border-hairline ${last ? 'border-b' : ''}`}>
      <div className="absolute inset-y-0 right-0 flex" aria-hidden={!isOpen}>
        <button type="button" tabIndex={isOpen ? 0 : -1} onClick={onTag} className={`${action} bg-hairline text-ink`}>
          Tag
        </button>
        <button type="button" tabIndex={isOpen ? 0 : -1} onClick={onSend} className={`${action} bg-ink text-surface`}>
          Send
        </button>
        <button
          type="button"
          tabIndex={isOpen ? 0 : -1}
          onClick={onDelete}
          className={`${action} bg-record text-[#FAFAF8]`}
        >
          Delete
        </button>
      </div>
      <motion.button
        type="button"
        onPointerDown={onPointerDown}
        onPointerUp={onPointerUp}
        onPointerCancel={() => (start.current = null)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            if (isOpen) setOpen(false);
            else onOpenSession();
          }
        }}
        animate={{ x: isOpen ? -ACTIONS_WIDTH : 0 }}
        transition={{ duration: 0.22, ease: SWIPE_EASE }}
        className="relative block w-full select-none bg-surface px-5 py-[17px] text-left"
        style={{ touchAction: 'pan-y' }}
      >
        <span className={`${rowText} truncate text-ink`}>{session.title}</span>
        <span className={`block ${metaText}`}>{meta}</span>
      </motion.button>
    </div>
  );
}
