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

const rowText = 'block text-row-title-sm leading-[1.3]';
const metaText = 'mt-1 font-mono text-eyebrow uppercase tracking-[0.06em] text-ink-muted';

export function DayHeader({ label }: { label: string }) {
  return <div className="px-2 pb-1.5 pt-3.5 font-mono text-eyebrow uppercase text-ink-muted">{label}</div>;
}

export function NowLine({ label }: { label: string }) {
  return (
    <div className="flex items-center gap-2 px-2 pb-1 pt-2" aria-label={label}>
      <span className="font-mono text-eyebrow uppercase tracking-[0.12em] text-signal">{label}</span>
      <span aria-hidden className="h-px flex-1 bg-signal opacity-45" />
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
      className="flex min-h-11 w-full items-center gap-2 px-2 pb-1 pt-[18px] text-left"
    >
      <span className="text-[15px] font-bold tracking-[-0.02em] text-ink">{label}</span>
      <span className="font-mono text-eyebrow uppercase tracking-[0.08em] text-ink-muted">
        {monthCountLabel(count, folded)}
      </span>
      <ChevronDown
        aria-hidden
        className={`ml-auto h-[13px] w-[13px] text-ink-muted transition-transform duration-200 ${folded ? '-rotate-90' : ''}`}
        strokeWidth={2}
      />
    </button>
  );
}

/** A calendar event later today. Tap → Recording. Upcoming rows do not swipe. */
export function UpcomingRow({ title, meta, onRecord }: { title: string; meta: string; onRecord: () => void }) {
  return (
    <button
      type="button"
      onClick={onRecord}
      className="mb-0.5 block w-full rounded-[11px] px-3 py-[11px] text-left transition-colors active:bg-lift/[0.78]"
    >
      <div className="flex items-center gap-2">
        <span className={`${rowText} min-w-0 flex-1 truncate text-ink-secondary`}>{title}</span>
        <span className="flex shrink-0 items-center gap-[5px] rounded-full border border-hairline px-[9px] py-1 text-[11.5px] font-semibold text-ink">
          <span aria-hidden className="h-1.5 w-1.5 rounded-full bg-signal" />
          Record
        </span>
      </div>
      <div className={metaText}>{meta}</div>
    </button>
  );
}

interface SessionRowProps {
  session: TimelineSession;
  meta: string;
  /** The session Home last opened: drawn lifted, as the sidebar draws its open session. */
  selected: boolean;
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
  selected,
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
    <div
      className={`relative mb-0.5 overflow-hidden rounded-[11px] border-[0.5px] ${
        selected ? 'border-ink/[0.14] shadow-row-selected' : 'border-transparent'
      }`}
    >
      <div className="absolute inset-y-0 right-0 flex" aria-hidden={!isOpen}>
        <button type="button" tabIndex={isOpen ? 0 : -1} onClick={onTag} className={`${action} bg-hairline text-ink`}>
          Tag
        </button>
        <button type="button" tabIndex={isOpen ? 0 : -1} onClick={onSend} className={`${action} bg-ink text-paper`}>
          Send
        </button>
        <button
          type="button"
          tabIndex={isOpen ? 0 : -1}
          onClick={onDelete}
          className={`${action} bg-signal text-paper`}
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
        // Opaque, so the actions behind it stay hidden until it slides away.
        className={`relative block w-full select-none px-3 py-[11px] text-left transition-colors active:bg-lift ${
          selected ? 'bg-lift' : 'bg-paper'
        }`}
        style={{ touchAction: 'pan-y' }}
      >
        <span className={`${rowText} truncate text-ink`}>{session.title}</span>
        <span className={`block ${metaText}`}>{meta}</span>
      </motion.button>
    </div>
  );
}
