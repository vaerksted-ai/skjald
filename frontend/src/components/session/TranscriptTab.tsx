'use client';

import React, { useEffect, useMemo, useRef } from 'react';
import { Pause, Play } from 'lucide-react';
import type { SessionLine, SessionView } from '@/services/sessionService';
import type { SessionAudio } from '@/components/ios/session/useSessionAudio';
import { cn } from '@/lib/utils';
import { isFlagged, lineAction, lineMarker } from './lineCorrection';
import { formatMoment } from './sessionFormat';
import { transcriptRows } from './transcriptRows';

/** The timestamp column shared by the Transcript and Notes tabs: cyan mono, 44 px wide. */
export const stampClass = 'w-11 shrink-0 pt-[3px] font-mono text-[12px] text-cyan';

/** At least three lines, four in five of them doubted: a marker on each says nothing. */
export function mostlyDoubted(lines: readonly Pick<SessionLine, 'edited' | 'lowConfidence'>[]): boolean {
  const doubted = lines.filter((l) => isFlagged(l)).length;
  return lines.length >= 3 && doubted * 5 >= lines.length * 4;
}

const LONG_PRESS_MS = 450;
const TAP_SLOP = 8;

function TranscriptLine({
  line,
  active,
  focused,
  desk,
  quiet,
  onTap,
  onEdit,
}: {
  line: SessionLine;
  active: boolean;
  focused: boolean;
  /** Nearly every line is doubted: the tab says so once, and the lines stop repeating it. */
  quiet: boolean;
  desk: boolean;
  onTap: () => void;
  /** Check or Edit, and a long press on the line. */
  onEdit: () => void;
}) {
  const timer = useRef<ReturnType<typeof setTimeout>>();
  const start = useRef<{ x: number; y: number } | null>(null);
  const fired = useRef(false);

  const cancel = () => {
    clearTimeout(timer.current);
    start.current = null;
  };

  const flagged = isFlagged(line) && !quiet;
  const marker = quiet && !line.edited ? null : lineMarker(line);
  return (
    <div
      id={`line-${line.id}`}
      className={cn(
        'flex items-start gap-1 border-t border-rule py-3.5',
        active || focused ? 'bg-hover' : flagged ? 'bg-pink/[0.06]' : '',
      )}
    >
      <button
        type="button"
        onPointerDown={(e) => {
          fired.current = false;
          start.current = { x: e.clientX, y: e.clientY };
          clearTimeout(timer.current);
          timer.current = setTimeout(() => {
            fired.current = true;
            onEdit();
          }, LONG_PRESS_MS);
        }}
        onPointerMove={(e) => {
          const s = start.current;
          if (s && (Math.abs(e.clientX - s.x) > TAP_SLOP || Math.abs(e.clientY - s.y) > TAP_SLOP)) cancel();
        }}
        onPointerUp={() => {
          const wasTap = start.current !== null && !fired.current;
          cancel();
          if (wasTap) onTap();
        }}
        onPointerLeave={cancel}
        onPointerCancel={cancel}
        onContextMenu={(e) => e.preventDefault()}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            onTap();
          }
        }}
        className="flex min-w-0 flex-1 select-none gap-3 text-left [-webkit-touch-callout:none]"
      >
        <span className={stampClass}>{line.t !== null ? formatMoment(line.t) : ''}</span>
        <span className="flex min-w-0 flex-1 flex-col gap-[3px]">
          {(line.speakerName || marker) && (
            <span className="text-[12.5px] font-semibold text-dim">
              {[line.speakerName, marker].filter(Boolean).join(' · ')}
            </span>
          )}
          <span className={cn('text-pretty leading-[1.5] text-fg', desk ? 'text-[17px]' : 'text-[16px]')}>
            {line.text}
          </span>
        </span>
      </button>
      <button
        type="button"
        onClick={onEdit}
        className="relative shrink-0 rounded-md px-1.5 py-1 font-mono text-[12px] uppercase tracking-[0.08em] text-dim after:absolute after:-inset-x-1 after:-inset-y-3 after:content-[''] hover:text-cyan active:text-cyan"
      >
        {quiet ? 'Edit' : lineAction(line)}
      </button>
    </div>
  );
}

/**
 * The Transcript tab (design handoff v5): a cyan mono timestamp column, the speaker's
 * name over each line, sans 16 px (17 on iPad/Mac). Tap a line to hear it; hold it, or
 * use Check/Edit, to correct a word or the speaker. Gaps ("Gap · 1 min 40 · call") sit
 * where they happened.
 */
export function TranscriptTab({
  session,
  audio,
  desk,
  onEditLine,
  focusLineId = null,
}: {
  session: SessionView;
  audio: SessionAudio;
  desk: boolean;
  onEditLine: (line: SessionLine) => void;
  focusLineId?: string | null;
}) {
  const rows = useMemo(() => transcriptRows(session), [session]);
  // A search result or an Ask citation opens here: bring its line into view.
  useEffect(() => {
    if (!focusLineId) return;
    document.getElementById(`line-${focusLineId}`)?.scrollIntoView({ block: 'center' });
  }, [focusLineId]);
  const quiet = mostlyDoubted(session.lines);
  const pct = audio.duration > 0 ? Math.min(100, (audio.current / audio.duration) * 100) : 0;
  const listening = audio.playing || audio.current > 0;

  return (
    <div className="animate-fade">
      <div className="font-mono text-[12px] uppercase tracking-[0.12em] text-dim">Transcript · {session.title}</div>

      {quiet && (
        <p role="status" className="mt-3 text-[13.5px] leading-normal text-pink">
          Most of this recording was hard to make out. Read it through, or try another transcriber in Settings.
        </p>
      )}

      {audio.available && (
        <div className="mt-4 flex items-center gap-3">
          <button
            type="button"
            onClick={audio.toggle}
            aria-label={audio.playing ? 'Pause' : 'Play'}
            className="press relative flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-fg text-page after:absolute after:-inset-1 after:content-['']"
          >
            {audio.playing ? (
              <Pause className="h-[13px] w-[13px]" fill="currentColor" strokeWidth={0} />
            ) : (
              <Play className="ml-0.5 h-[13px] w-[13px]" fill="currentColor" strokeWidth={0} />
            )}
          </button>
          <div className="flex flex-1 flex-col gap-[7px]">
            <div className="h-1 overflow-hidden rounded-full bg-track">
              <div
                className="h-1 rounded-full bg-cyan transition-[width] duration-300 ease-linear"
                style={{ width: `${pct}%` }}
              />
            </div>
            <div className="flex justify-between font-mono text-[12px] tabular-nums text-dim">
              <span>{formatMoment(audio.current) || '00:00'}</span>
              <span>{formatMoment(audio.duration) || '00:00'}</span>
            </div>
          </div>
        </div>
      )}

      <div className="mt-4 flex flex-col">
        {rows.map((row) =>
          row.kind === 'gap' ? (
            <div key={row.key} className="flex items-center gap-2.5 border-t border-rule py-3.5">
              <span className="font-mono text-[12px] uppercase tracking-[0.1em] text-dim">{row.label}</span>
            </div>
          ) : (
            <TranscriptLine
              key={row.line.id}
              line={row.line}
              desk={desk}
              quiet={quiet}
              focused={row.line.id === focusLineId}
              active={
                listening &&
                row.line.t !== null &&
                audio.current >= row.line.t &&
                (row.next === null || audio.current < row.next)
              }
              onTap={() => row.line.t !== null && audio.playFrom(row.line.t)}
              onEdit={() => {
                audio.pause();
                onEditLine(row.line);
              }}
            />
          ),
        )}
        {rows.length === 0 && (
          <p className="mt-4 font-serif text-[18px] leading-normal text-lede">Nothing was transcribed in this meeting.</p>
        )}
      </div>

      {rows.length > 0 && (
        <p className="mt-4 text-[13px] leading-normal text-dim">
          {desk ? 'Click a line to hear it. Edit fixes a word or the speaker.' : 'Tap a line to hear it. Hold it to fix a word or the speaker.'}
        </p>
      )}
    </div>
  );
}
