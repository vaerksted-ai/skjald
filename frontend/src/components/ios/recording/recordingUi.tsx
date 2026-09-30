'use client';

import React, { useEffect, useMemo, useRef, useState } from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { AnimatePresence, motion } from 'framer-motion';
import { AlignLeft, Bookmark, Globe, Pause, Play, Square } from 'lucide-react';
import { deskReducedTransparency } from '@/components/desk/deskUi';
import { hearsSystemAudioNow } from '@/hooks/usePlatform';
import { heardLanguagesLabel } from '@/lib/heardLanguages';

/** "12:41", or "1:02:41" past an hour. */
export function formatClock(totalSeconds: number): string {
  const s = Math.max(0, Math.floor(totalSeconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return h > 0 ? `${h}:${pad(m)}:${pad(sec)}` : `${pad(m)}:${pad(sec)}`;
}

/**
 * Active recording seconds, ticking smoothly between the backend's polled
 * `activeDuration` values and standing still while paused.
 */
export function useRecordingClock(activeDuration: number | null, paused: boolean): number {
  const base = useRef({ seconds: activeDuration ?? 0, at: Date.now() });
  const shown = useRef(activeDuration ?? 0);
  const [, setTick] = useState(0);

  useEffect(() => {
    base.current = { seconds: activeDuration ?? 0, at: Date.now() };
  }, [activeDuration]);

  // Pausing or resuming re-bases on what is on screen, so the time neither
  // jumps back to the last poll nor keeps counting through the pause.
  useEffect(() => {
    base.current = { seconds: shown.current, at: Date.now() };
    if (paused) return;
    const timer = setInterval(() => setTick((t) => t + 1), 250);
    return () => clearInterval(timer);
  }, [paused]);

  shown.current = paused ? base.current.seconds : base.current.seconds + (Date.now() - base.current.at) / 1000;
  return shown.current;
}

/**
 * 72 ink bars, each with its own opacity, height, speed and delay (design
 * prototype). Animated while recording; still while paused and, under Reduce
 * Motion, static at their full height. On a phone the row is wider than the
 * screen and is cropped evenly at both edges.
 */
export function Waveform({ running }: { running: boolean }) {
  const bars = useMemo(
    () =>
      Array.from({ length: 72 }, (_, i) => {
        const n = Math.abs(Math.sin(i * 1.21) * 0.6 + Math.sin(i * 0.37) * 0.4);
        const edge = 1 - Math.abs(i - 35.5) / 46;
        return { h: Math.round(16 + n * 120 * edge), o: 0.26 + n * 0.62, s: 0.9 + (i % 6) * 0.2, d: (i % 9) * 0.11 };
      }),
    [],
  );
  return (
    <div aria-hidden className="flex h-[140px] w-full max-w-[560px] items-center justify-center gap-[3px] overflow-hidden">
      {bars.map((b, i) => (
        <div
          key={i}
          className="w-[3px] shrink-0 origin-center rounded-full bg-ink motion-reduce:!animate-none"
          style={{
            height: b.h,
            opacity: b.o,
            animation: `wv ${b.s}s ease-in-out ${b.d}s infinite`,
            animationPlayState: running ? 'running' : 'paused',
          }}
        />
      ))}
    </div>
  );
}

/** A pulsing dot for recording states. */
export function BlipDot({ className = '', pulsing = true }: { className?: string; pulsing?: boolean }) {
  return (
    <span
      aria-hidden
      className={`h-2 w-2 shrink-0 rounded-full bg-current motion-reduce:animate-none ${pulsing ? 'animate-blip' : ''} ${className}`}
    />
  );
}

/** "Hearing Dansk, English · room mic …": nothing until a language has been heard. */
function HearingLine({ languages }: { languages: string[] }) {
  if (!languages.length) return null;
  return (
    <div className="flex max-w-full items-center gap-[9px] rounded-full border-[0.5px] border-ink/[0.16] bg-lift/60 px-4 py-2 text-[14px] text-ink-secondary shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
      <Globe aria-hidden className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={1.9} />
      <span>
        Hearing <strong className="font-semibold text-ink">{heardLanguagesLabel(languages)}</strong> ·{' '}
        {hearsSystemAudioNow() ? 'room mic + system audio' : 'room mic · put calls on speaker'}
      </span>
    </div>
  );
}

/** Pause, notes: 54 round with a 1.5px line. Notes turns ink while its panel is open. */
function RoundButton({
  label,
  onClick,
  disabled,
  pressed,
  badge,
  children,
}: {
  label: string;
  onClick: () => void;
  disabled?: boolean;
  /** For a toggle: whether it is on. */
  pressed?: boolean;
  badge?: number;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={pressed}
      onClick={onClick}
      disabled={disabled}
      className={`relative flex h-[54px] w-[54px] items-center justify-center rounded-full border-[1.5px] transition-colors active:scale-[0.96] disabled:opacity-50 ${
        pressed
          ? 'border-ink bg-ink text-paper'
          : 'border-hairline bg-transparent text-ink hover:border-ink-muted hover:bg-surface'
      }`}
    >
      {children}
      {!!badge && (
        <span className="absolute -right-[3px] -top-[3px] flex h-[19px] min-w-[19px] items-center justify-center rounded-full bg-accent px-[5px] font-mono text-[11px] text-paper">
          {badge}
        </span>
      )}
    </button>
  );
}

/**
 * The recording pane's centre column (design prototype "Recording"): status,
 * timer, what is heard, waveform, the latest line, Mark, and Pause · Stop · Notes.
 * The same on iPhone (60 px timer) and iPad/Mac (80 px).
 */
export function RecordingFace({
  variant,
  seconds,
  running,
  paused,
  languages,
  latestLine,
  mark,
  transport,
}: {
  variant: 'phone' | 'desk';
  seconds: number;
  running: boolean;
  paused: boolean;
  /** Languages heard so far, autonym-ready codes. */
  languages: string[];
  latestLine: string;
  mark: { label: string; justMarked: boolean; hasMarkers: boolean; onMark: () => void; shortcut?: string };
  transport: {
    onTogglePause: () => void;
    pauseDisabled: boolean;
    onStop: () => void;
    stopDisabled: boolean;
    noteCount: number;
    notesOpen: boolean;
    onToggleNotes: () => void;
  };
}) {
  const phone = variant === 'phone';
  const line = paused ? 'Paused — nothing is being written down.' : latestLine;
  return (
    <div
      className={`flex min-h-0 min-w-0 flex-1 flex-col items-center justify-center overflow-y-auto ${
        phone ? 'gap-[18px] px-5' : 'gap-[22px] p-10'
      }`}
    >
      <div
        className={`flex items-center gap-[9px] font-mono text-[11px] uppercase tracking-[0.14em] ${
          paused ? 'text-ink-muted' : 'text-signal'
        }`}
      >
        <BlipDot pulsing={running} />
        <span>{paused ? 'Paused' : 'Recording'} · on device</span>
      </div>
      <div
        role="timer"
        aria-label={`Recorded ${formatClock(seconds)}`}
        className={`font-mono font-normal leading-none tracking-[-0.04em] tabular-nums text-ink ${
          phone ? 'text-timer-phone' : 'text-timer'
        }`}
      >
        {formatClock(seconds)}
      </div>
      <HearingLine languages={languages} />
      <Waveform running={running} />
      <div
        aria-live="polite"
        className="min-h-[58px] w-full max-w-[560px] text-center font-serif text-[20px] leading-[1.45] text-ink-secondary [text-wrap:pretty]"
      >
        <AnimatePresence mode="wait">
          <motion.p
            key={line}
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.6 }}
            className="line-clamp-3"
          >
            {line}
          </motion.p>
        </AnimatePresence>
      </div>
      <button
        type="button"
        onClick={mark.onMark}
        className={`flex min-h-11 items-center gap-[9px] rounded-full border-[0.5px] px-5 py-[11px] text-[14px] font-semibold shadow-[inset_0_1px_0_rgba(255,255,255,0.7)] transition-colors active:scale-[0.97] ${
          mark.justMarked ? 'border-ink bg-ink text-paper' : 'border-ink/[0.18] bg-lift/60 text-ink hover:border-ink/40'
        }`}
      >
        <Bookmark aria-hidden className="h-3.5 w-3.5" strokeWidth={2} fill={mark.hasMarkers ? 'currentColor' : 'none'} />
        <span>{mark.label}</span>
        {mark.shortcut && <span className="font-mono text-[10.5px] text-ink-muted">{mark.shortcut}</span>}
      </button>
      <div className="mt-1 flex items-center gap-[22px]">
        <RoundButton
          label={paused ? 'Resume recording' : 'Pause recording'}
          onClick={transport.onTogglePause}
          disabled={transport.pauseDisabled}
        >
          {paused ? (
            <Play aria-hidden className="h-4 w-4" fill="currentColor" strokeWidth={0} />
          ) : (
            <Pause aria-hidden className="h-4 w-4" fill="currentColor" strokeWidth={0} />
          )}
        </RoundButton>
        <button
          type="button"
          aria-label="Stop"
          onClick={transport.onStop}
          disabled={transport.stopDisabled}
          className="flex h-[76px] w-[76px] items-center justify-center rounded-full bg-ink text-paper shadow-[0_12px_32px_rgba(14,13,28,0.24)] transition-[transform,background-color] hover:bg-ink-hover active:scale-[0.96] disabled:opacity-60"
        >
          <Square aria-hidden className="h-6 w-6" fill="currentColor" strokeWidth={0} />
        </button>
        <RoundButton
          label="Your notes"
          onClick={transport.onToggleNotes}
          pressed={transport.notesOpen}
          badge={transport.noteCount}
        >
          <AlignLeft aria-hidden className="h-[17px] w-[17px]" strokeWidth={1.9} />
        </RoundButton>
      </div>
    </div>
  );
}

/**
 * The centred card over the running recording (announcement, interruption):
 * radius 22, paper at .96 with a 30 px blur, over a light scrim. Radix Dialog
 * gives it role=dialog and a focus trap. It is drawn inside the recording pane
 * (which must be `relative`), not the window, so the sidebar stays in view.
 * Reduce Transparency swaps the blur for plain paper.
 */
export function RecordingDialog({
  open,
  width,
  onEscape,
  onOpenAutoFocus,
  children,
}: {
  open: boolean;
  /** The card's width on a screen wide enough for it, px (prototype: 520 announcement, 460 interruption). */
  width: number;
  /** Escape. Left out, Escape does nothing. */
  onEscape?: () => void;
  onOpenAutoFocus?: (event: Event) => void;
  children: React.ReactNode;
}) {
  return (
    <DialogPrimitive.Root open={open}>
      {open && (
        <div className="absolute inset-0 z-[60] flex items-center justify-center p-3">
          <DialogPrimitive.Overlay className="absolute inset-0 animate-fade bg-scrim motion-reduce:animate-none" />
          <DialogPrimitive.Content
            onEscapeKeyDown={(event) => {
              event.preventDefault();
              onEscape?.();
            }}
            onOpenAutoFocus={onOpenAutoFocus}
            style={{ maxWidth: width }}
            className={`relative max-h-full w-full animate-rise overflow-y-auto rounded-dialog border-[0.5px] border-ink/[0.16] bg-paper/[0.96] px-7 py-[26px] shadow-[0_24px_60px_rgba(14,13,28,0.22),inset_0_1px_0_rgba(255,255,255,0.9)] outline-none backdrop-blur-[30px] backdrop-saturate-[1.8] motion-reduce:animate-none ${deskReducedTransparency}`}
          >
            {children}
          </DialogPrimitive.Content>
        </div>
      )}
    </DialogPrimitive.Root>
  );
}
