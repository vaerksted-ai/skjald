'use client';

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { format } from 'date-fns';
import { useRouter } from 'next/navigation';
import { Check, Pause, Play, PanelRight, Share, Tag as TagIcon } from 'lucide-react';
import { toast } from 'sonner';
import { useConfig } from '@/contexts/ConfigContext';
import { deviceWordNow } from '@/hooks/usePlatform';
import { cn } from '@/lib/utils';
import { Destination, SessionView, sessionService } from '@/services/sessionService';
import { sessionMeta } from '@/lib/timeline';
import { consentWordingFor } from '@/lib/consentWording';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { GlassTab, GlassTabs } from '@/components/session/GlassTabs';
import { SessionFacts } from '@/components/session/SessionFacts';
import { SharePopover } from '@/components/session/SharePopover';
import {
  SessionDetails,
  SessionDetailsCards,
  SessionDetailsHeader,
  useSessionDetails,
} from '@/components/session/SessionDetails';
import { AskCitationTarget, SessionAsk } from '@/components/session/SessionAsk';
import { useIosHome } from '@/components/ios/home/IosHomeContext';
import { formatClock } from '@/components/ios/recording/recordingUi';
import { IosTagPicker } from '@/components/ios/session/IosTagPicker';
import { EditResult, EditTarget, IosEditLineSheet } from '@/components/ios/session/IosEditLineSheet';
import { useSessionAudio } from '@/components/ios/session/useSessionAudio';
import { DeskSessionMore, DeskTranscribeAgainDialog } from './DeskSessionMore';
import { useRetranscription } from '@/hooks/meeting-details/useRetranscription';
import { useRerunDiarization } from '@/hooks/meeting-details/useRerunDiarization';
import { DESK_EVENTS, deskReducedTransparency, useDeskEvent, useDeskKind } from './deskUi';

type TabKey = 'outcome' | 'transcript' | 'ask';
type Line = SessionView['lines'][number];

const TABS: GlassTab<TabKey>[] = [
  { key: 'outcome', label: 'Outcome' },
  { key: 'transcript', label: 'Transcript' },
  { key: 'ask', label: 'Ask' },
];

/** The Share popover: open or not, the destination to send to on opening (⌘↩), and where the keyboard lands (⌘E). */
interface ShareState {
  open: boolean;
  sendTo: string | null;
  focus: 'destinations' | 'copy';
}
const SHARE_CLOSED: ShareState = { open: false, sendTo: null, focus: 'destinations' };

const eyebrow = 'mb-0.5 font-mono text-eyebrow uppercase text-ink-muted';
const rowHover = 'hover:bg-surface/70';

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
  facts,
  onOpenDetails,
  onJumpTo,
  onWrite,
}: {
  session: SessionView;
  facts: SessionDetails['facts'];
  onOpenDetails: () => void;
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
    <div className="animate-fade">
      <h1 className="text-session-title text-ink">{session.title}</h1>
      <SessionFacts {...facts} onOpenDetails={onOpenDetails} />

      {!hasContent ? (
        outcome.status !== 'pending' && (
          <div className="mt-[18px]">
            <p className="font-serif text-outcome text-ink-secondary">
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
                      className={`mt-px flex h-[22px] w-[22px] shrink-0 items-center justify-center rounded-[6px] border-[1.5px] text-paper ${
                        isDone ? 'border-accent bg-accent' : 'border-line-strong'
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
          <span className="shrink-0 rounded-[5px] bg-accent/[0.12] px-[7px] py-[3px] font-mono text-[10.5px] uppercase tracking-[0.1em] text-accent">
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
    <div className="flex animate-fade flex-col gap-3.5">
      {audio.available && (
        <div className="flex items-center gap-3.5 rounded-[14px] border-[0.5px] border-ink/[0.14] bg-surface/[0.66] px-3.5 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.8)]">
          <button
            type="button"
            onClick={audio.toggle}
            aria-label={audio.playing ? 'Pause' : 'Play'}
            className="flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-ink text-paper hover:bg-ink/90"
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
              <span className="rounded-[5px] bg-accent/[0.12] px-2 py-[3px] font-mono text-[10.5px] uppercase tracking-[0.1em] text-accent">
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
              className="relative shrink-0 rounded-md px-1.5 py-1 font-mono text-[10px] uppercase tracking-[0.08em] text-ink-muted after:absolute after:-inset-x-2 after:-inset-y-2.5 after:content-[''] hover:bg-surface/90 hover:text-ink"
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
 * The iPad/Mac Session (design handoff v4): a transparent toolbar over the
 * reading column (title, tag, Outcome | Transcript | Ask, Details, Share), the
 * facts line under the title, and the Details panel that slides over the content.
 */
export function DeskSession({
  meetingId,
  initialTab = 'outcome',
  openSend = false,
  focusLineId = null,
  writeOnOpen = false,
}: {
  meetingId: string;
  initialTab?: TabKey;
  openSend?: boolean;
  focusLineId?: string | null;
  /** Just recorded: write the outcome now (Settings: auto-summary). */
  writeOnOpen?: boolean;
}) {
  const router = useRouter();
  const kind = useDeskKind();
  const mac = kind === 'mac';
  const { refresh: refreshHome } = useIosHome();
  const { meetings } = useSidebar();
  const { isAutoSummary } = useConfig();
  const [session, setSession] = useState<SessionView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<TabKey>(initialTab);
  const [focusLine, setFocusLine] = useState<string | null>(focusLineId);
  const [detailsOpen, setDetailsOpen] = useState(false);
  const [tags, setTags] = useState<string[]>([]);
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const [tagOpen, setTagOpen] = useState(false);
  const [share, setShare] = useState<ShareState>(openSend ? { ...SHARE_CLOSED, open: true } : SHARE_CLOSED);
  const [moreOpen, setMoreOpen] = useState(false);
  const [transcribeAgainOpen, setTranscribeAgainOpen] = useState(false);
  const [editing, setEditing] = useState<EditTarget | null>(null);
  const wroteRef = useRef(false);
  const panelRef = useRef<HTMLElement>(null);
  const detailsButtonRef = useRef<HTMLButtonElement>(null);

  // One load of the facts and the Details cards, shared by the facts line and the panel.
  const details = useSessionDetails(meetingId);
  const reloadDetails = details.reload;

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
    setFocusLine(focusLineId);
    setDetailsOpen(false);
    load();
    loadTags();
    sessionService.markOpened(meetingId).catch(() => {});
    sessionService
      .listDestinations()
      .then(setDestinations)
      .catch(() => {});
  }, [meetingId, initialTab, focusLineId, load, loadTags]);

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

  // Speaker separation, again (Details › More), and automatically after a new transcript.
  const separation = useRerunDiarization({
    meetingId,
    onComplete: () => {
      load();
      reloadDetails();
      refreshHome();
    },
  });
  const transcription = useRetranscription({
    meetingId,
    meetingFolderPath: session?.folderPath ?? null,
    onComplete: () => {
      load();
      reloadDetails();
      refreshHome();
      // A new transcript has no speakers yet.
      separation.rerun();
    },
  });

  // The panel's own edits (a note, a voice's name) also change what this screen shows.
  const panelDetails = useMemo<SessionDetails>(
    () => ({
      ...details,
      addNote: async (text) => {
        const ok = await details.addNote(text);
        if (ok) load();
        return ok;
      },
      nameVoice: async (voice, name) => {
        const ok = await details.nameVoice(voice, name);
        if (ok) load();
        return ok;
      },
    }),
    [details, load],
  );

  const jumpTo = (t: number) => {
    setTab('transcript');
    audio.playFrom(t);
  };

  const openCitation = (citation: AskCitationTarget) => {
    if (citation.meetingId !== meetingId) {
      router.push(
        `/meeting-details?id=${encodeURIComponent(citation.meetingId)}&tab=transcript&line=${encodeURIComponent(citation.lineId)}`,
      );
      return;
    }
    setFocusLine(citation.lineId);
    jumpTo(citation.t);
  };

  const closeDetails = useCallback(() => {
    // Give focus back to the button that opened the panel, not to nothing.
    if (panelRef.current?.contains(document.activeElement)) detailsButtonRef.current?.focus();
    setDetailsOpen(false);
  }, []);

  // A panel that opens takes focus, so the keyboard lands in it.
  useEffect(() => {
    if (detailsOpen) panelRef.current?.focus({ preventScroll: true });
  }, [detailsOpen]);

  // Esc closes the panel, unless a dialog or a popover above it is the thing to close.
  useEffect(() => {
    if (!detailsOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented || moreOpen || share.open) return;
      if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      closeDetails();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [detailsOpen, moreOpen, share.open, closeDetails]);

  const toggleDetails = () => (detailsOpen ? closeDetails() : setDetailsOpen(true));
  const openShare = (next: Omit<ShareState, 'open'> = { sendTo: null, focus: 'destinations' }) => {
    audio.pause();
    setShare({ open: true, ...next });
  };
  const onShareOpenChange = (open: boolean) => {
    if (open) {
      openShare();
      return;
    }
    setShare(SHARE_CLOSED);
    // A send may have gone out: the session's chip and Details read it back.
    load();
    reloadDetails();
    refreshHome();
  };

  useDeskEvent(DESK_EVENTS.exportSession, () => openShare({ sendTo: null, focus: 'copy' }));
  useDeskEvent(DESK_EVENTS.tagSession, () => setTagOpen(true));
  useDeskEvent(DESK_EVENTS.details, toggleDetails);
  useDeskEvent(DESK_EVENTS.share, () => openShare());
  useDeskEvent(DESK_EVENTS.sendDefault, () =>
    openShare({ sendTo: session?.sendTarget?.id ?? null, focus: 'destinations' }),
  );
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
      reloadDetails();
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
      reloadDetails();
    } catch (e) {
      toast.error('The correction could not be saved', { description: e instanceof Error ? e.message : String(e) });
    }
  };

  const writing = session.outcome.status === 'pending';
  const separating = separation.isProcessing || session.diarizationRunning;
  const busy = writing || transcription.isProcessing || separating;
  const markerCount = session.extras.markers.length;

  return (
    <div className="relative flex min-h-0 flex-1 flex-col bg-paper">
      <div className="scroll-edge-top absolute inset-x-0 top-0 z-30 flex h-[74px] items-center gap-4 pl-[26px] pr-5">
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
            className="glass press relative flex shrink-0 items-center gap-1.5 px-[11px] py-[5px] text-[12px] font-semibold text-ink shadow-[inset_0_1px_0_rgba(255,255,255,0.9)] after:absolute after:-inset-y-2.5 after:inset-x-0 after:content-[''] hover:bg-surface/90"
          >
            <TagIcon aria-hidden className="h-[11px] w-[11px]" strokeWidth={2} />
            <span>{session.tag ?? 'Tag'}</span>
          </button>
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-3">
          <GlassTabs
            variant="toolbar"
            label="View"
            items={TABS}
            value={tab}
            onValueChange={(t) => {
              setTab(t);
              // The player lives on the Transcript tab; do not leave it playing unseen.
              if (t !== 'transcript') audio.pause();
            }}
          />
          <button
            ref={detailsButtonRef}
            type="button"
            onClick={toggleDetails}
            aria-label="Details"
            aria-pressed={detailsOpen}
            title={mac ? 'Show details (⌥⌘I)' : 'Show details'}
            className={cn(
              "glass press relative flex h-9 w-9 shrink-0 items-center justify-center p-0 after:absolute after:-inset-1 after:content-[''] hover:border-ink/40",
              detailsOpen ? 'bg-ink text-paper' : 'text-ink',
            )}
          >
            <PanelRight aria-hidden className="h-[15px] w-[15px]" strokeWidth={1.9} />
          </button>
          <SharePopover
            meetingId={meetingId}
            tag={session.tag}
            open={share.open}
            onOpenChange={onShareOpenChange}
            sendTo={share.sendTo}
            focus={share.focus}
          >
            <button
              type="button"
              title={mac ? 'Share (⇧⌘S)' : 'Share'}
              className="press relative flex h-9 items-center gap-2 rounded-full bg-ink px-4 text-[13.5px] font-semibold text-paper shadow-[0_6px_16px_rgba(32,31,27,0.2),inset_0_1px_0_rgba(255,255,255,0.22),inset_0_-1px_0_rgba(0,0,0,0.4)] after:absolute after:-inset-y-1 after:inset-x-0 after:content-[''] hover:bg-ink/90"
            >
              <Share aria-hidden className="h-3.5 w-3.5" strokeWidth={2} />
              <span>Share</span>
            </button>
          </SharePopover>
        </div>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto pt-[70px]">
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
          <Banner>
            <span>
              Transcribed on device — writing the outcome from {markerCount} {markerCount === 1 ? 'marker' : 'markers'}.
            </span>
          </Banner>
        )}
        <div className="flex justify-center px-9 pb-[60px] pt-[30px]">
          <div className="min-w-0 max-w-[720px] flex-1">
            {tab === 'outcome' && (
              <OutcomeColumn
                session={session}
                facts={details.facts}
                onOpenDetails={() => setDetailsOpen(true)}
                onJumpTo={jumpTo}
                onWrite={writeOutcome}
              />
            )}
            {tab === 'transcript' && (
              <TranscriptColumn
                session={session}
                audio={audio}
                focusLineId={focusLine}
                onEdit={(line) => setEditing({ lineId: line.id, t: line.t, speakerId: line.speakerId, text: line.text })}
              />
            )}
            {tab === 'ask' && (
              <SessionAsk
                meetingId={meetingId}
                sessionCount={meetings.length}
                allScopeAvailable
                showReturnHint={mac}
                onOpenCitation={openCitation}
              />
            )}
          </div>
        </div>
      </div>

      {detailsOpen && (
        <aside
          ref={panelRef}
          tabIndex={-1}
          aria-label="Details"
          className={cn(
            'absolute bottom-0 right-0 top-[62px] z-[25] flex w-[320px] animate-slidein flex-col border-l-[0.5px] border-ink/[0.16] bg-paper/90 shadow-[-18px_0_40px_rgba(32,31,27,0.08)] outline-none backdrop-blur-[30px] backdrop-saturate-[1.8]',
            deskReducedTransparency,
          )}
        >
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-4">
            <SessionDetailsHeader onClose={closeDetails} />
            <SessionDetailsCards details={panelDetails} onJumpTo={jumpTo} />
          </div>
          {/* Outside the scrolling list, so the menu is not clipped by it. */}
          <div className="flex shrink-0 justify-end border-t border-ink/10 px-4 py-2">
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
        </aside>
      )}

      <IosTagPicker
        open={tagOpen}
        sessionTitle={session.title}
        currentTag={session.tag}
        tags={tags}
        destinations={destinations.map((d) => ({ name: d.name, autoTag: d.auto_tag }))}
        onPick={pickTag}
        onClose={() => setTagOpen(false)}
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
