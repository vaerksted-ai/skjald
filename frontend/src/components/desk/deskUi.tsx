'use client';

import React from 'react';
import { deviceKindNow } from '@/hooks/usePlatform';

/**
 * Shared pieces of the iPad/Mac layout (design prototype "Skjald iPad and Mac
 * v2"). Values are the prototype's; colours go through the v2 tokens.
 */

export type DeskKind = 'mac' | 'ipad' | 'other';

/**
 * Which desk layout this is: Mac (title bar, full-height sidebar), iPad
 * (floating sidebar, touch) or any other desktop. Read after mount so the
 * static export and the first client render agree.
 */
export function useDeskKind(): DeskKind {
  const [kind, setKind] = React.useState<DeskKind>('other');
  React.useEffect(() => {
    const k = deviceKindNow();
    setKind(k === 'mac' ? 'mac' : k === 'ipad' ? 'ipad' : 'other');
  }, []);
  return kind;
}

/**
 * Frosted surfaces with their own fill (the 0.72 sidebar and Mac title bar) are not
 * `.glass`, so they swap themselves for paper at 0.96 when Reduce Transparency or
 * Increase Contrast is on (README "Liquid Glass"), by the same three hooks as globals.css.
 */
export const deskReducedTransparency =
  "[@media(prefers-reduced-transparency:reduce)]:bg-paper/[0.96] [@media(prefers-reduced-transparency:reduce)]:[backdrop-filter:none] [@media(prefers-contrast:more)]:bg-paper/[0.96] [@media(prefers-contrast:more)]:[backdrop-filter:none] [html[data-reduce-transparency='true']_&]:bg-paper/[0.96] [html[data-reduce-transparency='true']_&]:[backdrop-filter:none]";

/** A shortcut hint: "⌘F". */
export function Kbd({ children }: { children: React.ReactNode }) {
  return (
    <span className="rounded-[5px] border-[0.5px] border-ink/[0.16] px-[5px] py-0.5 font-mono text-[10.5px] text-ink-muted">
      {children}
    </span>
  );
}

export const deskEyebrow = 'font-mono text-[10.5px] uppercase tracking-[0.14em] text-ink-muted';

/** Inspector card: glass, radius 16. */
export function InspectorCard({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="rounded-card border-[0.5px] border-ink/[0.14] bg-surface/[0.66] p-4 shadow-[inset_0_1px_0_rgba(255,255,255,0.8)]">
      <h3 className={deskEyebrow}>{title}</h3>
      {children}
    </section>
  );
}

/** Segmented control (Outcome | Transcript). */
export function Segmented<K extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: K;
  options: [K, string][];
  onChange: (key: K) => void;
  label: string;
}) {
  return (
    <div
      role="tablist"
      aria-label={label}
      className="flex gap-[3px] rounded-[12px] border-[0.5px] border-ink/[0.14] bg-surface/90 p-[3px] shadow-[inset_0_0.5px_0_rgba(255,255,255,0.8)]"
    >
      {options.map(([key, text]) => (
        <button
          key={key}
          type="button"
          role="tab"
          aria-selected={value === key}
          onClick={() => onChange(key)}
          className={`rounded-[9px] px-4 py-[7px] text-[13px] font-semibold ${
            value === key ? 'bg-paper text-ink shadow-[0_1px_2px_rgba(32,31,27,0.12)]' : 'text-ink-secondary'
          }`}
        >
          {text}
        </button>
      ))}
    </div>
  );
}

/** The 62 px glass toolbar over the detail pane. */
export const deskToolbar =
  'flex h-[62px] shrink-0 items-center gap-4 border-b-[0.5px] border-ink/[0.16] bg-paper/[0.72] px-[26px] shadow-[inset_0_0.5px_0_rgba(255,255,255,0.85)] backdrop-blur-[30px] backdrop-saturate-[1.8]';

/**
 * Keyboard shortcuts (design handoff §15) are dispatched as window events so
 * the screen that owns the action handles it: the session page exports, sends
 * and tags; the recording screen marks.
 */
export const DESK_EVENTS = {
  mark: 'skjald:mark',
  exportSession: 'skjald:export',
  sendDefault: 'skjald:send-default',
  tagSession: 'skjald:tag',
  playPause: 'skjald:play-pause',
} as const;

/** Listens for a shortcut event. Call `event.preventDefault()` to report it handled. */
export function useDeskEvent(name: string, handler: (event: CustomEvent) => void) {
  const ref = React.useRef(handler);
  ref.current = handler;
  React.useEffect(() => {
    const fn = (event: Event) => ref.current(event as CustomEvent);
    window.addEventListener(name, fn);
    return () => window.removeEventListener(name, fn);
  }, [name]);
}
