'use client';

import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Check, Pause, Play, Users } from 'lucide-react';
import type { SessionLine, SessionView } from '@/services/sessionService';
import { isFlagged, lineAction, lineLabel } from '@/components/session/lineCorrection';
import { consentWordingFor } from '@/lib/consentWording';
import { formatClock } from '../recording/recordingUi';
import type { SessionAudio } from './useSessionAudio';
import { deviceWordNow } from '@/hooks/usePlatform';

const eyebrow = 'mb-0.5 font-mono text-eyebrow uppercase text-ink-muted';

/** "1 min 40", "40 s". */
function gapLength(seconds: number): string {
  const m = Math.floor(seconds / 60);
  const s = Math.round(seconds % 60);
  if (m === 0) return `${s} s`;
  return s ? `${m} min ${s}` : `${m} min`;
}

// ---------------------------------------------------------------------------
// Outcome
// ---------------------------------------------------------------------------

function useDoneActions(meetingId: string) {
  const key = `skjald.actions-done.${meetingId}`;
  const [done, setDone] = useState<number[]>([]);
  useEffect(() => {
    try {
      setDone(JSON.parse(localStorage.getItem(key) ?? '[]'));
    } catch {
      setDone([]);
    }
  }, [key]);
  const toggle = (i: number) =>
    setDone((prev) => {
      const next = prev.includes(i) ? prev.filter((x) => x !== i) : [...prev, i];
      try {
        localStorage.setItem(key, JSON.stringify(next));
      } catch {
        // Per-device convenience only.
      }
      return next;
    });
  return { done, toggle };
}

export function IosOutcomeTab({
  session,
  onJumpTo,
  onAddNote,
  onWriteOutcome,
}: {
  session: SessionView;
  onJumpTo: (t: number) => void;
  onAddNote: () => void;
  onWriteOutcome: () => void;
}) {
  const { outcome, extras } = session;
  const { done, toggle } = useDoneActions(session.id);

  // A rewrite that is running or failed keeps the earlier outcome (summary
  // service); only show the "no outcome" states when there is nothing to show.
  const hasContent = !!outcome.summary || outcome.decisions.length > 0 || outcome.actions.length > 0;
  if (!hasContent) {
    const writing = outcome.status === 'pending';
    return (
      <div className="mt-[18px] animate-in fade-in duration-200">
        <p className="font-serif text-outcome text-ink-secondary">
          {writing
            ? `The outcome is being written on this ${deviceWordNow()}. It appears here when it is ready.`
            : outcome.status === 'failed'
              ? `The outcome could not be written${outcome.error ? `: ${outcome.error}` : ''}. The recording and the transcript are kept.`
              : 'No outcome has been written for this session yet.'}
        </p>
        {!writing && (
          <button
            type="button"
            onClick={onWriteOutcome}
            className="mt-5 min-h-11 rounded-full border-[1.5px] border-hairline px-[18px] py-2.5 text-[14px] font-semibold text-ink active:bg-surface"
          >
            {outcome.status === 'failed' ? 'Write it again' : 'Write the outcome'}
          </button>
        )}
        <Notes session={session} onAddNote={onAddNote} />
      </div>
    );
  }

  const notesCount = extras.notes.length;
  const consent = extras.consent;

  return (
    <div className="animate-in fade-in duration-200">
      {outcome.status === 'failed' && (
        <p className="mt-[18px] text-[14px] leading-normal text-ink-muted">
          Writing it again failed{outcome.error ? `: ${outcome.error}` : ''}. This is the earlier outcome.
        </p>
      )}
      {outcome.summary && (
        <p className="mt-[18px] whitespace-pre-line font-serif text-outcome text-ink-secondary">
          {outcome.summary}
        </p>
      )}

      {outcome.decisions.length > 0 && (
        <>
          <div className={`${eyebrow} mt-[38px]`}>Decisions</div>
          {outcome.decisions.map((d, i) => (
            <button
              key={i}
              type="button"
              onClick={() => d.t !== null && onJumpTo(d.t)}
              className="flex w-full gap-3.5 border-t border-hairline py-[15px] text-left text-[17px] leading-[1.4] text-ink active:bg-surface"
            >
              {d.t !== null && (
                <span className="shrink-0 pt-1 font-mono text-[11.5px] text-ink-muted">{formatClock(d.t)}</span>
              )}
              <span>{d.text}</span>
            </button>
          ))}
        </>
      )}

      {outcome.actions.length > 0 && (
        <>
          <div className={`${eyebrow} mt-[34px]`}>Actions</div>
          {outcome.actions.map((a, i) => {
            const isDone = done.includes(i);
            return (
              <button
                key={i}
                type="button"
                role="checkbox"
                aria-checked={isDone}
                onClick={() => toggle(i)}
                className={`flex w-full items-start gap-3.5 border-t border-hairline py-[15px] text-left active:bg-surface ${
                  i === outcome.actions.length - 1 ? 'border-b' : ''
                }`}
              >
                <span
                  className={`mt-px flex h-[22px] w-[22px] shrink-0 items-center justify-center rounded-[6px] border-[1.5px] text-paper ${
                    isDone ? 'border-ink bg-ink' : 'border-line-strong'
                  }`}
                >
                  {isDone && <Check className="h-[13px] w-[13px]" strokeWidth={3} />}
                </span>
                <span
                  className={`flex-1 text-[17px] leading-[1.4] ${isDone ? 'text-ink-muted line-through' : 'text-ink'}`}
                >
                  {a.text}
                </span>
              </button>
            );
          })}
        </>
      )}

      <Notes session={session} onAddNote={onAddNote} />

      <div className="mt-[30px] flex items-start gap-3 rounded-field border border-hairline px-4 py-[15px]">
        <span className="shrink-0 rounded-badge bg-accent/[0.12] px-[7px] py-[3px] font-mono text-[10.5px] uppercase tracking-[0.1em] text-accent">
          AI
        </span>
        <span className="flex-1 text-[14px] leading-[1.5] text-ink-secondary">
          Written by a model on this {deviceWordNow()} from {session.lines.length} {session.lines.length === 1 ? 'line' : 'lines'}{' '}
          and your {notesCount} {notesCount === 1 ? 'note' : 'notes'}. The transcript is what was said; this is a
          reading of it.
        </span>
      </div>

      {consent && (
        <>
          <div className={`${eyebrow} mt-[30px]`}>Provenance</div>
          <div className="flex w-full items-center gap-3 border-y border-hairline py-[15px]">
            <span className="flex-1">
              <span className="block text-[15.5px] font-semibold text-ink">Consent record</span>
              <span className="mt-1 block font-mono text-meta uppercase text-ink-muted">
                Announced · {consentWordingFor(consent.region).label || consent.region}
              </span>
            </span>
          </div>
        </>
      )}
    </div>
  );
}

/** "What you typed": notes stamped with their moment; notes added afterwards have none. */
function Notes({ session, onAddNote }: { session: SessionView; onAddNote: () => void }) {
  return (
    <>
      <div className={`${eyebrow} mt-[34px]`}>What you typed</div>
      {session.extras.notes.map((n, i) => (
        <div key={i} className="flex gap-3.5 border-t border-hairline py-3.5">
          {n.t >= 0 && <span className="shrink-0 pt-1 font-mono text-[11.5px] text-accent">{formatClock(n.t)}</span>}
          <span className="flex-1 text-[17px] leading-[1.45] text-ink">{n.text}</span>
        </div>
      ))}
      <button
        type="button"
        onClick={onAddNote}
        className="flex min-h-11 w-full items-center gap-2 border-t border-hairline py-[13px] text-left text-[14.5px] font-semibold text-accent active:bg-surface"
      >
        Add a note
      </button>
    </>
  );
}

// ---------------------------------------------------------------------------
// Transcript
// ---------------------------------------------------------------------------

type Row =
  | { kind: 'line'; line: SessionLine; next: number | null }
  | { kind: 'gap'; key: string; label: string };

/** Lines with gaps ("Gap · 1 min 40 · call") placed where they happened. */
function transcriptRows(session: SessionView): Row[] {
  const gaps = [...session.extras.gaps].sort((a, b) => a.t - b.t);
  const rows: Row[] = [];
  let g = 0;
  session.lines.forEach((line, i) => {
    while (g < gaps.length && line.t !== null && gaps[g].t <= line.t) {
      rows.push({ kind: 'gap', key: `gap-${g}`, label: `Gap · ${gapLength(gaps[g].duration)} · ${gaps[g].reason}` });
      g++;
    }
    const next = session.lines.slice(i + 1).find((l) => l.t !== null)?.t ?? null;
    rows.push({ kind: 'line', line, next });
  });
  for (; g < gaps.length; g++) {
    rows.push({ kind: 'gap', key: `gap-${g}`, label: `Gap · ${gapLength(gaps[g].duration)} · ${gaps[g].reason}` });
  }
  return rows;
}

const LONG_PRESS_MS = 450;
const TAP_SLOP = 8;

function TranscriptLine({
  line,
  active,
  focused,
  onTap,
  onEdit,
}: {
  line: SessionLine;
  active: boolean;
  focused: boolean;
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

  const who = lineLabel(line);
  const flagged = isFlagged(line);

  return (
    <div
      id={`line-${line.id}`}
      className={`-mx-2 flex w-[calc(100%+16px)] items-start gap-1 rounded-icon px-2 py-1.5 ${
        active || focused ? 'bg-accent/[0.08]' : flagged ? 'bg-signal/[0.06]' : ''
      }`}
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
        <span className={`shrink-0 pt-1 font-mono text-[11px] ${active ? 'text-accent' : 'text-ink-muted'}`}>
          {line.t !== null ? formatClock(line.t) : ''}
        </span>
        <span className="flex-1">
          {who && (
            <span className="mb-[3px] block font-mono text-[10.5px] uppercase tracking-[0.12em] text-ink-muted">
              {who}
            </span>
          )}
          <span className="block text-[16px] leading-normal text-ink">{line.text}</span>
        </span>
      </button>
      <button
        type="button"
        onClick={onEdit}
        className="relative shrink-0 rounded-md px-1.5 py-1 font-mono text-[10px] uppercase tracking-[0.08em] text-ink-muted after:absolute after:-inset-x-1 after:-inset-y-3 after:content-[''] active:bg-surface active:text-ink"
      >
        {lineAction(line)}
      </button>
    </div>
  );
}

export function IosTranscriptTab({
  session,
  audio,
  onEditLine,
  onOpenSpeakers,
  focusLineId = null,
}: {
  session: SessionView;
  audio: SessionAudio;
  onEditLine: (line: SessionLine) => void;
  onOpenSpeakers: () => void;
  focusLineId?: string | null;
}) {
  const rows = useMemo(() => transcriptRows(session), [session]);
  // A search result opens here: bring its line into view once.
  useEffect(() => {
    if (!focusLineId) return;
    document.getElementById(`line-${focusLineId}`)?.scrollIntoView({ block: 'center' });
  }, [focusLineId]);
  const pct = audio.duration > 0 ? Math.min(100, (audio.current / audio.duration) * 100) : 0;
  const listening = audio.playing || audio.current > 0;

  return (
    <div className="flex flex-col gap-4 animate-in fade-in duration-200">
      {session.speakers.length > 0 && (
        <div className="flex gap-2">
          <button
            type="button"
            onClick={onOpenSpeakers}
            className="flex min-h-11 items-center gap-[7px] rounded-full border-[1.5px] border-hairline px-[13px] py-2 text-[14px] font-semibold text-ink active:bg-surface"
          >
            <Users aria-hidden className="h-4 w-4" strokeWidth={1.9} />
            <span>
              {session.speakers.length} {session.speakers.length === 1 ? 'speaker' : 'speakers'}
            </span>
          </button>
        </div>
      )}
      {audio.available && (
        <div className="flex items-center gap-3 rounded-field border border-hairline bg-surface px-3 py-2.5">
          <button
            type="button"
            onClick={audio.toggle}
            aria-label={audio.playing ? 'Pause' : 'Play'}
            className="relative flex h-[38px] w-[38px] shrink-0 items-center justify-center rounded-full bg-ink text-paper after:absolute after:-inset-[3px] after:content-['']"
          >
            {audio.playing ? (
              <Pause className="h-4 w-4" fill="currentColor" strokeWidth={0} />
            ) : (
              <Play className="ml-0.5 h-4 w-4" fill="currentColor" strokeWidth={0} />
            )}
          </button>
          <div className="flex flex-1 flex-col gap-[7px]">
            <div className="h-1 overflow-hidden rounded-full bg-hairline">
              <div
                className="h-1 rounded-full bg-ink transition-[width] duration-300 ease-linear"
                style={{ width: `${pct}%` }}
              />
            </div>
            <div className="flex justify-between font-mono text-meta tabular-nums text-ink-muted">
              <span>{formatClock(audio.current)}</span>
              <span className="px-2 text-center">Tap a line to hear it · Edit fixes a word or the speaker</span>
              <span>{formatClock(audio.duration)}</span>
            </div>
          </div>
        </div>
      )}

      <div className="flex flex-col gap-4">
        {rows.map((row) =>
          row.kind === 'gap' ? (
            <div key={row.key} className="flex items-center gap-2.5 py-0.5">
              <span className="rounded-badge border border-hairline bg-surface px-[7px] py-[3px] font-mono text-[10.5px] uppercase tracking-[0.1em] text-ink-secondary">
                {row.label}
              </span>
              <span aria-hidden className="h-px flex-1 bg-hairline" />
            </div>
          ) : (
            <TranscriptLine
              key={row.line.id}
              line={row.line}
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
      </div>

      <p className="pt-1.5 text-[14px] leading-normal text-ink-muted">
        Hold a line to fix a word or rename the speaker.
      </p>
    </div>
  );
}
