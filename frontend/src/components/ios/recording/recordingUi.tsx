'use client';

import React, { useEffect, useMemo, useRef, useState } from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { AlignLeft, Pause, Play } from 'lucide-react';
import { deskReducedTransparency } from '@/components/desk/deskUi';
import { deviceWordNow } from '@/hooks/usePlatform';
import { ghostClock, hearingLabel, markHint, markPinX, recordingStatusLabel } from '@/lib/recordingFace';
import { recordingService } from '@/services/recordingService';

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
 * One line to say when the playback output is Bluetooth (recordings can sound sped up or
 * distorted through it; the recording itself is fine). Null when it is not, or unknown.
 */
export function useBluetoothPlaybackNotice(active: boolean): string | null {
  const [notice, setNotice] = useState<string | null>(null);
  useEffect(() => {
    if (!active) return;
    let live = true;
    recordingService
      .getActiveAudioOutput()
      .then((out) => {
        if (live && out.is_bluetooth) {
          setNotice('Playing through Bluetooth. Review this recording on speakers or wired headphones.');
        }
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [active]);
  return notice;
}

/**
 * 48 bars, each with its own opacity, height, speed and delay (design prototype "Recording").
 * Animated while recording; still while paused and, under Reduce Motion, at their full
 * height. It is one button: a tap drops a marker, which stays as a white pin with a cyan
 * ripple ring that plays once.
 */
function MarkerWave({
  running,
  wide,
  markers,
  onMark,
}: {
  running: boolean;
  wide: boolean;
  markers: number[];
  onMark: () => void;
}) {
  const bars = useMemo(
    () =>
      Array.from({ length: 48 }, (_, i) => {
        const n = Math.abs(Math.sin(i * 1.21) * 0.6 + Math.sin(i * 0.37) * 0.4);
        const edge = 1 - Math.abs(i - 23.5) / 30;
        return { h: Math.round(14 + n * 100 * edge), o: 0.3 + n * 0.65, s: 0.9 + (i % 6) * 0.2, d: (i % 9) * 0.11 };
      }),
    [],
  );
  return (
    <button
      type="button"
      onClick={onMark}
      aria-label="Tap to mark this moment"
      className={`relative flex w-full items-center justify-center p-0 ${
        wide ? 'h-[170px] max-w-[620px] gap-[5px]' : 'h-[150px] gap-1'
      }`}
    >
      {bars.map((b, i) => (
        <div
          key={i}
          aria-hidden
          className={`shrink-0 rounded-full bg-on-sunset motion-reduce:!animate-none ${wide ? 'w-[5px]' : 'w-1'}`}
          style={{
            height: b.h,
            opacity: b.o,
            animation: `wv ${b.s}s ease-in-out ${b.d}s infinite`,
            animationPlayState: running ? 'running' : 'paused',
          }}
        />
      ))}
      {markers.map((t, i) => {
        const x = markPinX(t, i);
        return (
          <React.Fragment key={i}>
            <span
              aria-hidden
              className="absolute top-2 h-1.5 w-1.5 rounded-full bg-on-sunset shadow-[0_0_10px_currentColor]"
              style={{ left: `${x}%` }}
            />
            <span
              aria-hidden
              className="pointer-events-none absolute -top-3.5 h-10 w-10 animate-ripple rounded-full border-[1.5px] border-cyan shadow-[0_0_16px_currentColor] text-cyan motion-reduce:hidden"
              style={{ left: `calc(${x}% - 17px)` }}
            />
          </React.Fragment>
        );
      })}
    </button>
  );
}

/** Pause, notes: 58 glass rounds on the sunset ground. */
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
      className={`relative flex h-[58px] w-[58px] items-center justify-center rounded-full border-[0.5px] border-on-sunset/40 text-on-sunset backdrop-blur-[20px] transition-colors active:scale-[0.96] disabled:opacity-50 ${
        pressed ? 'bg-on-sunset/[0.28]' : 'bg-on-sunset/[0.14] hover:bg-on-sunset/25'
      }`}
    >
      {children}
      {!!badge && (
        <span className="absolute -right-1 -top-1 flex h-5 min-w-[20px] items-center justify-center rounded-full bg-on-sunset px-1.5 text-[12px] font-semibold text-pink">
          {badge}
        </span>
      )}
    </button>
  );
}

/**
 * The recording screen (design handoff v5, "Recording"): the sunset-deep ground takes the
 * whole pane and powers on like a CRT with one scanline. Status pill and what is heard on
 * top, the counter with its LCD ghost, the wave you tap to mark a moment, the live line and
 * hint, and Pause · Done · Notes. Pausing drifts two VHS tracking bars; a call brings the
 * inline `notice`. The same on iPhone (88 px counter) and iPad/Mac (132 px).
 */
export function RecordingFace({
  variant,
  seconds,
  running,
  paused,
  interrupted,
  languages,
  latestLine,
  markers,
  onMark,
  transport,
  notice,
  playbackNotice,
  children,
}: {
  variant: 'phone' | 'desk';
  seconds: number;
  running: boolean;
  paused: boolean;
  /** A call holds the microphone: the status says so. */
  interrupted: boolean;
  /** Languages heard so far. */
  languages: string[];
  latestLine: string;
  /** Seconds at which each marker was dropped. */
  markers: number[];
  onMark: () => void;
  transport: {
    onTogglePause: () => void;
    pauseDisabled: boolean;
    onDone: () => void;
    doneDisabled: boolean;
    noteCount: number;
    notesOpen: boolean;
    onToggleNotes: () => void;
  };
  /** The inline glass card above the controls (a call, a low battery). */
  notice?: React.ReactNode;
  /** One line under the header, e.g. the Bluetooth playback warning. */
  playbackNotice?: string | null;
  /** Overlays inside the ground, such as the notes sheet. */
  children?: React.ReactNode;
}) {
  const phone = variant === 'phone';
  const clock = formatClock(seconds);
  const line = paused ? '' : latestLine;
  return (
    <div
      className="bg-sunset-deep text-on-sunset absolute inset-0 flex animate-crt flex-col overflow-hidden motion-reduce:animate-none"
      style={{ transformOrigin: 'center' }}
    >
      <div
        aria-hidden
        className="pointer-events-none absolute inset-x-0 h-[14%] animate-scan bg-gradient-to-b from-transparent via-on-sunset/[0.28] to-transparent motion-reduce:hidden"
      />
      {paused && (
        <>
          <div aria-hidden className="pointer-events-none absolute inset-x-0 h-[3px] animate-tracking bg-on-sunset/35 motion-reduce:hidden" />
          <div
            aria-hidden
            className="pointer-events-none absolute inset-x-0 h-[9px] animate-tracking bg-on-sunset/[0.12] motion-reduce:hidden"
            style={{ animationDelay: '-1.1s' }}
          />
        </>
      )}

      <div
        className={`flex items-center justify-between gap-3 ${phone ? 'px-7' : 'px-8'}`}
        style={{ paddingTop: phone ? 'calc(env(safe-area-inset-top) + 16px)' : '28px' }}
      >
        <div className="flex items-center gap-2 font-mono text-eyebrow uppercase">
          <BlipDot className="bg-on-sunset" pulsing={running} />
          <span role="status">{recordingStatusLabel(paused, interrupted)}</span>
        </div>
        <span className="min-w-0 truncate font-mono text-eyebrow uppercase text-on-sunset/90">
          {hearingLabel(languages, phone ? 'on device' : `on this ${deviceWordNow()}`)}
        </span>
      </div>
      {playbackNotice && (
        <p className={`mt-2 text-[13px] leading-[1.4] text-on-sunset/90 ${phone ? 'px-7' : 'px-8'}`}>{playbackNotice}</p>
      )}

      <div
        className={`relative flex min-h-0 flex-1 flex-col items-center justify-center ${
          phone ? 'gap-[34px] px-7' : 'gap-9 px-10'
        }`}
      >
        <div
          role="timer"
          aria-label={`Recorded ${clock}`}
          className={`relative font-mono leading-none tracking-[-0.05em] tabular-nums ${
            phone ? 'text-[88px]' : 'text-[132px]'
          }`}
        >
          <span aria-hidden className="pointer-events-none absolute inset-0 opacity-10">
            {ghostClock(clock)}
          </span>
          <span className="relative [text-shadow:0_0_22px_currentColor]">{clock}</span>
        </div>
        <MarkerWave running={running} wide={!phone} markers={markers} onMark={onMark} />
        <p
          key={line}
          aria-live="polite"
          className={`animate-fade text-center font-serif leading-[1.45] [text-wrap:pretty] motion-reduce:animate-none ${
            phone ? 'min-h-[62px] max-w-[320px] text-[21px]' : 'min-h-[72px] max-w-[560px] text-[26px]'
          }`}
        >
          {line}
        </p>
        <p
          aria-live="polite"
          className={`font-mono text-eyebrow uppercase text-on-sunset/85 ${phone ? '-mt-[18px]' : '-mt-6'}`}
        >
          {markHint(markers.length)}
        </p>
      </div>

      {notice}

      <div
        className="flex items-center justify-center gap-7 px-7"
        style={{ paddingBottom: phone ? 'calc(env(safe-area-inset-bottom) + 24px)' : '40px', paddingTop: phone ? 0 : 8 }}
      >
        <RoundButton
          label={paused ? 'Resume recording' : 'Pause recording'}
          onClick={transport.onTogglePause}
          disabled={transport.pauseDisabled}
        >
          {paused ? (
            <Play aria-hidden className="h-[18px] w-[18px]" fill="currentColor" strokeWidth={0} />
          ) : (
            <Pause aria-hidden className="h-[18px] w-[18px]" fill="currentColor" strokeWidth={0} />
          )}
        </RoundButton>
        <button
          type="button"
          aria-label="Done"
          onClick={transport.onDone}
          disabled={transport.doneDisabled}
          className={`h-16 rounded-full bg-on-sunset text-[17px] font-semibold text-pink shadow-xl transition-transform active:scale-[0.96] disabled:opacity-60 ${
            phone ? 'px-9' : 'px-10'
          }`}
        >
          Done
        </button>
        <RoundButton
          label="Your notes"
          onClick={transport.onToggleNotes}
          pressed={transport.notesOpen}
          badge={transport.noteCount}
        >
          <AlignLeft aria-hidden className="h-[18px] w-[18px]" strokeWidth={2} />
        </RoundButton>
      </div>
      {children}
    </div>
  );
}

/**
 * The centred card over the running recording (announcement): radius 22, paper at .96 with a
 * 30 px blur, over a light scrim. Radix Dialog gives it role=dialog and a focus trap. It is
 * drawn inside the recording pane (which must be `relative`), not the window, so the sidebar
 * stays in view. Reduce Transparency swaps the blur for plain paper.
 */
export function RecordingDialog({
  open,
  width,
  onEscape,
  onOpenAutoFocus,
  children,
}: {
  open: boolean;
  /** The card's width on a screen wide enough for it, px. */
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
