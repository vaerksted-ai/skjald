'use client';

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { format } from 'date-fns';
import { ArrowRight, Check, Lock, Pause, Play, Tag as TagIcon } from 'lucide-react';
import { toast } from 'sonner';
import { useConfig } from '@/contexts/ConfigContext';
import { deviceWordNow } from '@/hooks/usePlatform';
import { Destination, SessionView, sessionService } from '@/services/sessionService';
import { sessionMeta } from '@/lib/timeline';
import { consentWordingFor } from '@/lib/consentWording';
import { languageName } from '@/components/TranscriptionLanguageSelector';
import { useIosHome } from '@/components/ios/home/IosHomeContext';
import { formatClock } from '@/components/ios/recording/recordingUi';
import { IosTagPicker } from '@/components/ios/session/IosTagPicker';
import { IosSendSheet } from '@/components/ios/session/IosSendSheet';
import { EditResult, EditTarget, IosEditLineSheet } from '@/components/ios/session/IosEditLineSheet';
import { useSessionAudio } from '@/components/ios/session/useSessionAudio';
import { DeskExportPopover } from './DeskExportPopover';
import { DeskSessionMore, DeskTranscribeAgainDialog } from './DeskSessionMore';
import { useRetranscription } from '@/hooks/meeting-details/useRetranscription';
import { useRerunDiarization } from '@/hooks/meeting-details/useRerunDiarization';
import { DESK_EVENTS, deskToolbar, InspectorCard, Segmented, useDeskEvent } from './deskUi';

type TabKey = 'outcome' | 'transcript';
type Line = SessionView['lines'][number];

const eyebrow = 'mb-0.5 font-mono text-[10px] uppercase tracking-[0.14em] text-ink-muted';
const rowHover = 'hover:bg-surface-raised/70';

/** "TUE 28 JULY · 14:02 · 48 MIN · DA, EN" (uppercased by style). */
function headerMeta(s: SessionView): string {
  return `${format(new Date(s.startedAt), 'EEE d MMMM')} · ${sessionMeta({ ...s, tag: null, status: null })}`;
}

function gapLength(seconds: number): string {
  const m = Math.floor(seconds / 60);
  const s = Math.round(seconds % 60);
  if (m === 0) return `${s} s`;
  return s ? `${m} min ${s}` : `${m} min`;
}

function megabytes(bytes: number): string {
  return `${Math.max(1, Math.round(bytes / (1024 * 1024)))} MB`;
}

/** Actions ticked off on this device (a per-device convenience, like the phone's). */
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
        // Storage unavailable: still ticks for this visit.
      }
      return next;
    });
  return { done, toggle };
}

function OutcomeColumn({
  session,
  onJumpTo,
  onWrite,
}: {
  session: SessionView;
  onJumpTo: (t: number) => void;
  onWrite: () => void;
}) {
  const { outcome, extras } = session;
  const { done, toggle } = useDoneActions(session.id);
  const notes = extras.notes;
  const consent = extras.consent;
  // A rewrite that is running or failed keeps the earlier outcome (summary service).
  const hasContent = !!outcome.summary || outcome.decisions.length > 0 || outcome.actions.length > 0;

  return (
    <div className="animate-in fade-in duration-200">
      <h1 className="text-[34px] font-bold leading-[1.1] tracking-[-0.032em] text-ink">{session.title}</h1>

      {!hasContent ? (
        outcome.status !== 'pending' && (
          <div className="mt-[18px]">
            <p className="font-serif text-[21px] leading-normal text-ink-secondary">
              {outcome.status === 'failed'
                ? `The outcome could not be written${outcome.error ? `: ${outcome.error}` : ''}. The recording and the transcript are kept.`
                : 'No outcome has been written for this session yet.'}
            </p>
            <button
              type="button"
              onClick={onWrite}
              className="mt-5 rounded-full border-[1.5px] border-hairline px-[18px] py-2.5 text-[14px] font-semibold text-ink hover:border-ink-muted"
            >
              {outcome.status === 'failed' ? 'Write it again' : 'Write the outcome'}
            </button>
          </div>
        )
      ) : (
        <>
          {outcome.status === 'failed' && (
            <p className="mt-3 text-[14px] leading-normal text-ink-muted">
              Writing it again failed{outcome.error ? `: ${outcome.error}` : ''}. This is the earlier outcome.
            </p>
          )}
          {outcome.summary && (
            <p className="mt-[18px] whitespace-pre-line font-serif text-[21px] leading-normal text-ink-secondary">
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
                  className={`flex w-full gap-3.5 border-t border-hairline py-[15px] text-left text-[17px] leading-[1.4] text-ink ${rowHover}`}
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
                    className={`flex w-full items-start gap-3.5 border-t border-hairline py-[15px] text-left ${rowHover} ${
                      i === outcome.actions.length - 1 ? 'border-b' : ''
                    }`}
                  >
                    <span
                      className={`mt-px flex h-5 w-5 shrink-0 items-center justify-center rounded-md border-[1.5px] text-[#FAFAF8] ${
                        isDone ? 'border-accent bg-accent' : 'border-ink-muted'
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
        </>
      )}

      {notes.length > 0 && (
        <>
          <div className={`${eyebrow} mt-[34px]`}>What you typed</div>
          {notes.map((n, i) => (
            <div key={i} className="flex gap-3.5 border-t border-hairline py-3.5">
              {n.t >= 0 && (
                <span className="shrink-0 pt-1 font-mono text-[11.5px] text-accent">{formatClock(n.t)}</span>
              )}
              <span className="flex-1 text-[17px] leading-[1.45] text-ink">{n.text}</span>
            </div>
          ))}
        </>
      )}

      {hasContent && (
        <div className="mt-[30px] flex items-start gap-3 rounded-[14px] border border-hairline px-4 py-[15px]">
          <span className="shrink-0 rounded-badge bg-accent/[0.12] px-[7px] py-[3px] font-mono text-[10.5px] uppercase tracking-[0.1em] text-accent">
            AI
          </span>
          <span className="flex-1 text-[14px] leading-normal text-ink-secondary">
            Written by a model on this {deviceWordNow()} from {session.lines.length}{' '}
            {session.lines.length === 1 ? 'line' : 'lines'} and your {notes.length === 1 ? 'note' : 'notes'}. The
            transcript is what was said; this is a reading of it.
            {consent && ` Consent: announced · ${consentWordingFor(consent.region).label || consent.region}.`}
          </span>
        </div>
      )}
    </div>
  );
}

/** Lines with gaps ("Gap · 1 min 40 · call") where they happened. */
type Row = { kind: 'line'; line: Line; next: number | null } | { kind: 'gap'; key: string; label: string };

function transcriptRows(session: SessionView): Row[] {
  const gaps = [...session.extras.gaps].sort((a, b) => a.t - b.t);
  const rows: Row[] = [];
  let g = 0;
  const gapRow = (i: number): Row => ({
    kind: 'gap',
    key: `gap-${i}`,
    label: `Gap · ${gapLength(gaps[i].duration)} · ${gaps[i].reason}`,
  });
  session.lines.forEach((line, i) => {
    while (g < gaps.length && line.t !== null && gaps[g].t <= line.t) rows.push(gapRow(g++));
    const next = session.lines.slice(i + 1).find((l) => l.t !== null)?.t ?? null;
    rows.push({ kind: 'line', line, next });
  });
  while (g < gaps.length) rows.push(gapRow(g++));
  return rows;
}

function TranscriptColumn({
  session,
  audio,
  focusLineId,
  onEdit,
}: {
  session: SessionView;
  audio: ReturnType<typeof useSessionAudio>;
  focusLineId: string | null;
  onEdit: (line: Line) => void;
}) {
  const rows = useMemo(() => transcriptRows(session), [session]);
  useEffect(() => {
    if (focusLineId) document.getElementById(`line-${focusLineId}`)?.scrollIntoView({ block: 'center' });
  }, [focusLineId]);
  const pct = audio.duration > 0 ? Math.min(100, (audio.current / audio.duration) * 100) : 0;
  const listening = audio.playing || audio.current > 0;

  return (
    <div className="flex flex-col gap-3.5 animate-in fade-in duration-200">
      {audio.available && (
        <div className="flex items-center gap-3.5 rounded-[14px] border-[0.5px] border-ink/[0.14] bg-surface-raised/[0.66] px-3.5 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.8)]">
          <button
            type="button"
            onClick={audio.toggle}
            aria-label={audio.playing ? 'Pause' : 'Play'}
            className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-ink text-surface hover:bg-ink/90"
          >
            {audio.playing ? (
              <Pause className="h-[13px] w-[13px]" fill="currentColor" strokeWidth={0} />
            ) : (
              <Play className="ml-0.5 h-[13px] w-[13px]" fill="currentColor" strokeWidth={0} />
            )}
          </button>
          <div className="flex flex-1 flex-col gap-[7px]">
            <div className="h-1 overflow-hidden rounded-full bg-hairline">
              <div className="h-1 rounded-full bg-ink transition-[width] duration-300 ease-linear" style={{ width: `${pct}%` }} />
            </div>
            <div className="flex justify-between gap-3 font-mono text-[10.5px] tabular-nums text-ink-muted">
              <span>{formatClock(audio.current)}</span>
              <span className="truncate">Click a line to hear it · Edit fixes a word or the speaker</span>
              <span>{formatClock(audio.duration)}</span>
            </div>
          </div>
        </div>
      )}

      {rows.map((row) => {
        if (row.kind === 'gap') {
          return (
            <div key={row.key} className="flex items-center gap-3 py-1">
              <span className="rounded-[5px] border border-hairline bg-surface-raised px-2 py-[3px] font-mono text-[10.5px] uppercase tracking-[0.1em] text-ink-secondary">
                {row.label}
              </span>
              <span aria-hidden className="h-px flex-1 bg-hairline" />
            </div>
          );
        }
        const { line, next } = row;
        const active =
          listening && line.t !== null && audio.current >= line.t && (next === null || audio.current < next);
        const who = [line.speakerName, line.edited ? 'edited' : null].filter(Boolean).join(' · ');
        return (
          <div
            key={line.id}
            id={`line-${line.id}`}
            className={`-mx-2.5 flex items-start gap-2.5 rounded-[10px] px-2.5 py-1.5 ${
              active || line.id === focusLineId ? 'bg-accent/[0.08]' : ''
            }`}
          >
            <button
              type="button"
              onClick={() => line.t !== null && audio.playFrom(line.t)}
              className="flex min-w-0 flex-1 gap-4 text-left"
            >
              <span className={`shrink-0 pt-[5px] font-mono text-[11.5px] ${active ? 'text-accent' : 'text-ink-muted'}`}>
                {line.t !== null ? formatClock(line.t) : ''}
              </span>
              <span className="flex-1">
                {who && (
                  <span className="mb-1 block font-mono text-[10px] uppercase tracking-[0.12em] text-ink-muted">{who}</span>
                )}
                <span className="block text-[17.5px] leading-[1.55] text-ink">{line.text}</span>
              </span>
            </button>
            <button
              type="button"
              onClick={() => {
                audio.pause();
                onEdit(line);
              }}
              className="shrink-0 rounded-md px-1.5 py-1 font-mono text-[10px] uppercase tracking-[0.08em] text-ink-muted hover:bg-surface-raised/90 hover:text-ink"
            >
              Edit
            </button>
          </div>
        );
      })}
      {rows.length === 0 && (
        <p className="font-serif text-[18px] leading-normal text-ink-muted">Nothing was transcribed in this session.</p>
      )}
    </div>
  );
}

function Inspector({
  session,
  onAddNote,
  onJumpTo,
}: {
  session: SessionView;
  onAddNote: (text: string) => Promise<void>;
  onJumpTo: (t: number) => void;
}) {
  const [draft, setDraft] = useState('');
  const commit = async () => {
    if (!draft.trim()) return;
    await onAddNote(draft.trim());
    setDraft('');
  };
  // Markers carry only a moment; show the line that was being said then.
  const markers = session.extras.markers.map((m) => {
    const line = [...session.lines].reverse().find((l) => l.t !== null && l.t <= m.t) ?? session.lines[0];
    return { t: m.t, text: line?.text ?? 'Marked moment' };
  });
  const audioLine = session.audioPath
    ? `The recording is kept here${session.audioBytes ? ` — ${megabytes(session.audioBytes)}` : ''}.`
    : 'The recording has been dropped; the text is kept.';
  const sendLine = session.ruleDestination
    ? `${session.tag} sends the outcome to ${session.ruleDestination} on its own; the recording never goes.`
    : 'Nothing is sent until you click Send; the recording never goes.';

  return (
    <aside className="hidden w-[284px] shrink-0 flex-col gap-3 min-[1180px]:flex">
      {session.languages.length > 0 && (
        <InspectorCard title="Languages heard">
          <div className="mt-2.5 flex flex-wrap gap-1.5">
            {session.languages.map((code) => (
              <span key={code} className="rounded-full bg-ink px-[11px] py-[5px] text-[13px] font-semibold text-surface">
                {languageName(code)}
              </span>
            ))}
          </div>
        </InspectorCard>
      )}

      <InspectorCard title="Your notes">
        <div className="mt-1.5 flex flex-col">
          {session.extras.notes.map((n, i) => (
            <div key={i} className="flex items-baseline gap-2.5 border-t border-ink/10 py-[9px]">
              {n.t >= 0 && <span className="shrink-0 font-mono text-[10.5px] text-accent">{formatClock(n.t)}</span>}
              <span className="flex-1 text-[13.5px] leading-[1.4] text-ink">{n.text}</span>
            </div>
          ))}
        </div>
        <div className="mt-2.5 flex h-9 items-center gap-2 rounded-[10px] border-[0.5px] border-ink/[0.16] bg-lift/70 px-[11px]">
          <input
            type="text"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') commit();
            }}
            placeholder="Add a note"
            aria-label="Add a note"
            className="min-w-0 flex-1 bg-transparent text-[13.5px] text-ink outline-none placeholder:text-ink-muted"
          />
          <button
            type="button"
            onClick={commit}
            aria-label="Save note"
            className="flex h-5 w-5 shrink-0 items-center justify-center rounded-md bg-ink text-surface"
          >
            <ArrowRight className="h-[11px] w-[11px]" strokeWidth={2.4} />
          </button>
        </div>
      </InspectorCard>

      {markers.length > 0 && (
        <InspectorCard title="Your markers">
          <div className="mt-1.5 flex flex-col">
            {markers.map((m, i) => (
              <button
                key={i}
                type="button"
                onClick={() => onJumpTo(m.t)}
                className="flex w-full items-baseline gap-2.5 border-t border-ink/10 py-[9px] text-left hover:bg-lift/50"
              >
                <span className="font-mono text-[10.5px] text-ink-muted">{formatClock(m.t)}</span>
                <span className="line-clamp-2 text-[13.5px] leading-[1.35] text-ink">{m.text}</span>
              </button>
            ))}
          </div>
        </InspectorCard>
      )}

      <InspectorCard title="Where it lives">
        <div className="mt-2.5 flex items-center gap-[9px] text-[13.5px] text-ink">
          <Lock aria-hidden className="h-3.5 w-3.5 text-accent" strokeWidth={2} />
          <span>This {deviceWordNow()} only</span>
        </div>
        <p className="mt-2 text-[12.5px] leading-[1.45] text-ink-secondary">
          {audioLine} {sendLine}
        </p>
      </InspectorCard>
    </aside>
  );
}

/** A progress line under the toolbar (the prototype's "writing the outcome" banner). */
function Banner({ children }: { children: React.ReactNode }) {
  return (
    <div className="mx-[26px] mt-5 flex items-center gap-3 rounded-[13px] border-[0.5px] border-accent/[0.28] bg-accent/10 px-4 py-[13px] text-[14px] text-ink animate-in fade-in duration-300">
      <span
        aria-hidden
        className="h-3.5 w-3.5 shrink-0 animate-spin rounded-full border-[2.4px] border-accent border-r-transparent motion-reduce:animate-none"
      />
      {children}
    </div>
  );
}

/**
 * The iPad/Mac Session (design handoff §15): toolbar with title, tag, Outcome
 * | Transcript, "Send to <destination>" and Export; the reading column; and
 * the inspector rail with languages, notes, markers and where it lives.
 */
export function DeskSession({
  meetingId,
  initialTab = 'outcome',
  openSend = false,
  openExport = false,
  focusLineId = null,
  writeOnOpen = false,
}: {
  meetingId: string;
  initialTab?: TabKey;
  openSend?: boolean;
  openExport?: boolean;
  focusLineId?: string | null;
  /** Just recorded: write the outcome now (Settings: auto-summary). */
  writeOnOpen?: boolean;
}) {
  const { refresh: refreshHome } = useIosHome();
  const { isAutoSummary } = useConfig();
  const [session, setSession] = useState<SessionView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<TabKey>(initialTab);
  const [tags, setTags] = useState<string[]>([]);
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const [tagOpen, setTagOpen] = useState(false);
  const [send, setSend] = useState<{ to: string | null } | null>(openSend ? { to: null } : null);
  const [exportOpen, setExportOpen] = useState(openExport);
  const [moreOpen, setMoreOpen] = useState(false);
  const [transcribeAgainOpen, setTranscribeAgainOpen] = useState(false);
  const [editing, setEditing] = useState<EditTarget | null>(null);
  const wroteRef = useRef(false);

  const load = useCallback(async () => {
    try {
      setSession(await sessionService.getSession(meetingId));
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, [meetingId]);

  const loadTags = useCallback(() => {
    sessionService
      .listTags()
      .then((t) => setTags(t.map((x) => x.name)))
      .catch(() => {});
  }, []);

  useEffect(() => {
    setSession(null);
    setTab(initialTab);
    load();
    loadTags();
    sessionService.markOpened(meetingId).catch(() => {});
    sessionService
      .listDestinations()
      .then(setDestinations)
      .catch(() => {});
  }, [meetingId, initialTab, load, loadTags]);

  useEffect(() => setExportOpen(openExport), [openExport, meetingId]);

  const writeOutcome = useCallback(async () => {
    try {
      await sessionService.writeOutcome(meetingId);
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
    load();
    refreshHome();
  }, [meetingId, load, refreshHome]);

  // Straight from a recording: write the outcome, unless the user turned that off.
  useEffect(() => {
    if (!writeOnOpen || !isAutoSummary || wroteRef.current || !session) return;
    if (session.outcome.status !== 'none' || session.lines.length === 0) return;
    wroteRef.current = true;
    writeOutcome();
  }, [writeOnOpen, isAutoSummary, session, writeOutcome]);

  // While the outcome is being written, pick it up when it lands.
  useEffect(() => {
    if (session?.outcome.status !== 'pending') return;
    const timer = setInterval(() => {
      load();
      refreshHome();
    }, 3000);
    return () => clearInterval(timer);
  }, [session?.outcome.status, load, refreshHome]);

  const audio = useSessionAudio(session?.audioPath ?? null, session?.duration ?? 0);

  // Speaker separation, again (Session › More), and automatically after a new transcript.
  const separation = useRerunDiarization({
    meetingId,
    onComplete: () => {
      load();
      refreshHome();
    },
  });
  const transcription = useRetranscription({
    meetingId,
    meetingFolderPath: session?.folderPath ?? null,
    onComplete: () => {
      load();
      refreshHome();
      // A new transcript has no speakers yet.
      separation.rerun();
    },
  });

  const jumpTo = (t: number) => {
    setTab('transcript');
    audio.playFrom(t);
  };

  useDeskEvent(DESK_EVENTS.exportSession, () => setExportOpen((o) => !o));
  useDeskEvent(DESK_EVENTS.tagSession, () => setTagOpen(true));
  useDeskEvent(DESK_EVENTS.sendDefault, () => {
    audio.pause();
    setSend({ to: session?.sendTarget?.id ?? null });
  });
  // Space: plays or pauses the transcript's player; also stops audio left playing.
  useDeskEvent(DESK_EVENTS.playPause, (e) => {
    if (!audio.available || (tab !== 'transcript' && !audio.playing)) return;
    e.preventDefault();
    audio.toggle();
  });

  if (!session) {
    return (
      <div className="flex flex-1 items-center justify-center px-8 text-center text-[15px] text-ink-muted">
        {error ?? ''}
      </div>
    );
  }

  const pickTag = async (tag: string | null) => {
    try {
      await sessionService.setMeetingTag(meetingId, tag);
      setTagOpen(false);
      await load();
      loadTags();
      refreshHome();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
  };

  const saveEdit = async (target: EditTarget, result: EditResult) => {
    const original = session.lines.find((l) => l.id === target.lineId);
    if (!original) return;
    const textChanged = result.text.trim() !== original.text.trim() && result.text.trim() !== '';
    const speakerChanged = result.speakerId !== null && result.speakerId !== original.speakerId;
    try {
      if (speakerChanged && result.everyLineFromVoice && original.speakerId) {
        const name = session.speakers.find((s) => s.id === result.speakerId)?.name;
        if (name) await sessionService.renameSpeaker(meetingId, original.speakerId, name);
        if (textChanged) await sessionService.editLine(meetingId, original.id, result.text, null);
      } else if (speakerChanged || textChanged) {
        await sessionService.editLine(
          meetingId,
          original.id,
          textChanged ? result.text : null,
          speakerChanged ? result.speakerId : null,
        );
      }
      setEditing(null);
      await load();
    } catch (e) {
      toast.error('The correction could not be saved', { description: e instanceof Error ? e.message : String(e) });
    }
  };

  const sendLabel = session.sendTarget ? `Send to ${session.sendTarget.name}` : 'Send the outcome';
  const writing = session.outcome.status === 'pending';
  const separating = separation.isProcessing || session.diarizationRunning;
  const busy = writing || transcription.isProcessing || separating;
  const markerCount = session.extras.markers.length;

  return (
    <div className="relative flex min-h-0 flex-1 flex-col bg-surface">
      <div className={`absolute inset-x-0 top-0 z-30 ${deskToolbar}`}>
        <div className="flex min-w-0 items-center gap-3">
          <div className="min-w-0">
            <div className="truncate text-[15.5px] font-semibold tracking-[-0.015em] text-ink">{session.title}</div>
            <div className="mt-0.5 truncate font-mono text-[10.5px] uppercase tracking-[0.08em] text-ink-muted">
              {headerMeta(session)}
            </div>
          </div>
          <button
            type="button"
            onClick={() => setTagOpen(true)}
            className="flex shrink-0 items-center gap-1.5 rounded-full border-[0.5px] border-ink/20 bg-lift/60 px-[11px] py-[5px] text-[12px] font-semibold text-ink shadow-[inset_0_1px_0_rgba(255,255,255,0.9)] hover:bg-surface-raised/90"
          >
            <TagIcon aria-hidden className="h-[11px] w-[11px]" strokeWidth={2} />
            <span>{session.tag ?? 'Tag'}</span>
          </button>
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-3">
          <Segmented
            label="View"
            value={tab}
            onChange={(t) => {
              setTab(t);
              setExportOpen(false);
              // The player lives on the Transcript tab; do not leave it playing unseen.
              if (t !== 'transcript') audio.pause();
            }}
            options={[
              ['outcome', 'Outcome'],
              ['transcript', 'Transcript'],
            ]}
          />
          <button
            type="button"
            onClick={() => {
              audio.pause();
              setExportOpen(false);
              setSend({ to: null });
            }}
            className="flex h-9 items-center gap-2 rounded-[11px] bg-ink px-4 text-[13.5px] font-semibold text-surface shadow-[0_6px_16px_rgba(17,17,16,0.2),inset_0_1px_0_rgba(255,255,255,0.22),inset_0_-1px_0_rgba(0,0,0,0.4)] hover:bg-ink/90"
          >
            <ArrowRight aria-hidden className="h-3.5 w-3.5" strokeWidth={2} />
            <span className="max-w-[180px] truncate">{sendLabel}</span>
          </button>
          <DeskExportPopover meetingId={meetingId} open={exportOpen} onOpenChange={setExportOpen} />
          <DeskSessionMore
            meetingId={meetingId}
            folderPath={session.folderPath}
            open={moreOpen}
            onOpenChange={setMoreOpen}
            busy={busy}
            onWriteAgain={writeOutcome}
            onTranscribeAgain={() => {
              audio.pause();
              setTranscribeAgainOpen(true);
            }}
            onSeparateAgain={separation.rerun}
          />
        </div>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto pt-[62px]">
        {transcription.isProcessing && (
          <Banner>
            <span className="flex-1">
              Transcribing again on this {deviceWordNow()}
              {transcription.progress
                ? ` — ${transcription.progress.stage} · ${Math.round(transcription.progress.progress_percentage)}%`
                : '…'}
            </span>
            <button
              type="button"
              onClick={transcription.cancel}
              className="shrink-0 text-[13.5px] font-semibold text-accent hover:text-ink"
            >
              Cancel
            </button>
          </Banner>
        )}
        {separating && !transcription.isProcessing && <Banner>Separating speakers from the recording…</Banner>}
        {writing && (
          <div className="mx-[26px] mt-5 flex items-center gap-3 rounded-[13px] border-[0.5px] border-accent/[0.28] bg-accent/10 px-4 py-[13px] animate-in fade-in duration-300">
            <span
              aria-hidden
              className="h-3.5 w-3.5 shrink-0 animate-spin rounded-full border-[2.4px] border-accent border-r-transparent motion-reduce:animate-none"
            />
            <span className="text-[14px] text-ink">
              Transcribed on device — writing the outcome from {markerCount}{' '}
              {markerCount === 1 ? 'marker' : 'markers'}.
            </span>
          </div>
        )}
        <div className="flex items-start gap-[34px] px-[26px] pb-[60px] pt-[30px]">
          <div className="min-w-0 max-w-[680px] flex-1">
            {tab === 'outcome' ? (
              <OutcomeColumn session={session} onJumpTo={jumpTo} onWrite={writeOutcome} />
            ) : (
              <TranscriptColumn
                session={session}
                audio={audio}
                focusLineId={focusLineId}
                onEdit={(line) => setEditing({ lineId: line.id, t: line.t, speakerId: line.speakerId, text: line.text })}
              />
            )}
          </div>
          <Inspector
            session={session}
            onJumpTo={jumpTo}
            onAddNote={async (text) => {
              await sessionService.addNote(meetingId, text);
              await load();
            }}
          />
        </div>
      </div>

      <IosTagPicker
        open={tagOpen}
        sessionTitle={session.title}
        currentTag={session.tag}
        tags={tags}
        destinations={destinations.map((d) => ({ name: d.name, autoTag: d.auto_tag }))}
        onPick={pickTag}
        onClose={() => setTagOpen(false)}
      />
      <IosSendSheet
        open={send !== null}
        meetingId={meetingId}
        tag={session.tag}
        sendTo={send?.to ?? null}
        onClose={() => {
          setSend(null);
          load();
          refreshHome();
        }}
        onDone={() => {
          setSend(null);
          refreshHome();
        }}
        onShareFile={() => {
          setSend(null);
          setExportOpen(true);
        }}
      />
      <DeskTranscribeAgainDialog
        open={transcribeAgainOpen}
        onClose={() => setTranscribeAgainOpen(false)}
        onStart={transcription.start}
      />
      <IosEditLineSheet
        target={editing}
        speakers={session.speakers}
        onHear={() => editing?.t != null && audio.playFrom(editing.t)}
        onCancel={() => setEditing(null)}
        onSave={(result) => editing && saveEdit(editing, result)}
      />
    </div>
  );
}
