'use client';

import React, { useEffect, useMemo, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { DIALOG_CARD, usePresentation } from '../presentation';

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
 * Ink bars (design prototypes): 46 on iPhone, 72 wider and taller on iPad/Mac.
 * Animated while recording; still while paused and, under Reduce Motion,
 * static at their full height.
 */
export function Waveform({ running, variant = 'phone' }: { running: boolean; variant?: 'phone' | 'desk' }) {
  const desk = variant === 'desk';
  const bars = useMemo(
    () =>
      desk
        ? Array.from({ length: 72 }, (_, i) => {
            const n = Math.abs(Math.sin(i * 1.21) * 0.6 + Math.sin(i * 0.37) * 0.4);
            const edge = 1 - Math.abs(i - 35.5) / 46;
            return { h: Math.round(16 + n * 128 * edge), o: 0.26 + n * 0.62, s: 0.9 + (i % 6) * 0.2, d: (i % 9) * 0.11 };
          })
        : Array.from({ length: 46 }, (_, i) => {
            const n = Math.abs(Math.sin(i * 1.37) * 0.62 + Math.sin(i * 0.41) * 0.38);
            const edge = 1 - Math.abs(i - 22.5) / 30;
            return { h: Math.round(14 + n * 112 * edge), o: 0.28 + n * 0.6, s: 0.9 + (i % 5) * 0.22, d: (i % 7) * 0.13 };
          }),
    [desk],
  );
  return (
    <div
      aria-hidden
      className={
        desk
          ? 'flex h-[150px] w-full max-w-[760px] items-center justify-center gap-1'
          : 'mt-11 flex h-[132px] items-center justify-center gap-[3px]'
      }
    >
      {bars.map((b, i) => (
        <div
          key={i}
          className="w-[3px] origin-center rounded-full bg-ink motion-reduce:!animate-none"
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

/**
 * The bottom card that rises over the running recording (consent,
 * interruption): prototype radius 26, glass, over a light scrim.
 */
export function RecordingCard({ open, label, children }: { open: boolean; label: string; children: React.ReactNode }) {
  const presentation = usePresentation();
  if (presentation === 'dialog') {
    return (
      <AnimatePresence>
        {open && (
          <motion.div
            className="absolute inset-0 z-[60] flex items-center justify-center bg-ink/[0.28]"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.2 }}
          >
            <motion.div
              role="dialog"
              aria-modal="true"
              aria-label={label}
              className={`${DIALOG_CARD} w-[540px]`}
              initial={{ opacity: 0, y: 8 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: 8 }}
              transition={{ duration: 0.28, ease: [0.2, 0.8, 0.2, 1] }}
            >
              {children}
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    );
  }
  return (
    <AnimatePresence>
      {open && (
        <motion.div
          className="absolute inset-0 z-[60] flex flex-col justify-end bg-ink/30 backdrop-blur-[2px]"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.2 }}
        >
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={label}
            className="rounded-t-[26px] border-t-[0.5px] border-glass-edge bg-surface/[0.94] px-6 pt-[22px] shadow-[0_-20px_50px_rgba(17,17,16,0.2)] backdrop-blur-[40px] backdrop-saturate-[1.8]"
            style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 24px)' }}
            initial={{ y: '100%' }}
            animate={{ y: 0 }}
            exit={{ y: '100%' }}
            transition={{ duration: 0.3, ease: [0.2, 0.8, 0.2, 1] }}
          >
            {children}
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
