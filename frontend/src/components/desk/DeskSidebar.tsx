'use client';

import React, { Suspense, useEffect, useMemo, useRef, useState } from 'react';
import { usePathname, useRouter, useSearchParams } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { ChevronDown, Download, Lock, Pause, Play, Search, Settings, Square } from 'lucide-react';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { deviceKindNow } from '@/hooks/usePlatform';
import { usePermissionCheck } from '@/hooks/usePermissionCheck';
import { sessionMeta, TimelineItem, TimelineSession } from '@/lib/timeline';
import { useIosHome } from '@/components/ios/home/IosHomeContext';
import { BlipDot, formatClock, useRecordingClock } from '@/components/ios/recording/recordingUi';
import { Kbd } from './deskUi';

const SEARCH_DEBOUNCE_MS = 250;
const LONG_PRESS_MS = 450;

interface Moment {
  meetingId: string;
  lineId: string;
  t: number | null;
  text: string;
}

const eyebrow = 'font-mono text-[10.5px] uppercase tracking-[0.14em] text-ink-muted';
const rowMeta = 'mt-1 font-mono text-[10.5px] uppercase tracking-[0.06em] text-ink-muted';

/** Inline Tag · Send · Delete strip under a row (right-click on Mac, hold on iPad). */
function RowActions({
  onTag,
  onSend,
  onDelete,
  onClose,
}: {
  onTag: () => void;
  onSend: () => void;
  onDelete: () => void;
  onClose: () => void;
}) {
  const btn = 'rounded-[9px] px-[11px] py-1.5 text-[12px] font-semibold';
  return (
    <div className="flex gap-1.5 px-1 pb-2 pt-0.5 animate-in fade-in duration-150">
      <button
        type="button"
        onClick={onTag}
        autoFocus
        className={`${btn} border-[0.5px] border-ink/20 bg-lift/70 text-ink hover:bg-surface`}
      >
        Tag
      </button>
      <button type="button" onClick={onSend} className={`${btn} bg-ink text-surface hover:bg-ink/90`}>
        Send
      </button>
      <button type="button" onClick={onDelete} className={`${btn} bg-record text-[#FAFAF8] hover:opacity-90`}>
        Delete
      </button>
      <button
        type="button"
        onClick={onClose}
        aria-label="Close"
        className="ml-auto font-mono text-[10px] text-ink-muted hover:text-ink"
      >
        Esc
      </button>
    </div>
  );
}

function SessionButton({
  session,
  meta,
  snippet,
  selected,
  onOpen,
  onActions,
}: {
  session: TimelineSession;
  meta: string;
  snippet?: string;
  selected: boolean;
  onOpen: () => void;
  onActions: () => void;
}) {
  const press = useRef<ReturnType<typeof setTimeout>>();
  const held = useRef(false);
  const cancel = () => clearTimeout(press.current);
  return (
    <button
      type="button"
      onClick={() => {
        if (held.current) held.current = false;
        else onOpen();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        onActions();
      }}
      onPointerDown={(e) => {
        if (e.pointerType !== 'touch') return;
        held.current = false;
        press.current = setTimeout(() => {
          held.current = true;
          onActions();
        }, LONG_PRESS_MS);
      }}
      onPointerUp={cancel}
      onPointerLeave={cancel}
      onPointerCancel={cancel}
      aria-current={selected ? 'page' : undefined}
      className={`mb-0.5 block w-full select-none rounded-[11px] border-[0.5px] px-3 py-[11px] text-left [-webkit-touch-callout:none] ${
        selected
          ? 'border-ink/[0.14] bg-lift/[0.78] shadow-[0_2px_8px_rgba(17,17,16,0.08),inset_0_1px_0_rgba(255,255,255,0.9)]'
          : 'border-transparent hover:bg-lift/50'
      }`}
    >
      <span className="block text-[14.5px] font-semibold leading-[1.3] tracking-[-0.01em] text-ink">
        {session.title}
      </span>
      <span className={`block ${rowMeta}`}>{meta}</span>
      {snippet && (
        <span className="mt-1.5 line-clamp-2 block font-serif text-[14px] leading-[1.4] text-ink-secondary">
          “{snippet}”
        </span>
      )}
    </button>
  );
}

/** The timeline and search results. Needs the search params, so it sits under Suspense. */
function SidebarList({ query }: { query: string }) {
  const router = useRouter();
  const pathname = usePathname();
  const params = useSearchParams();
  const selectedId = pathname.startsWith('/meeting-details') ? params.get('id') : null;
  const { items, sessions, ui, toggleMonth, openRowId, setOpenRowId, openTag, openSend, askDelete, loaded } =
    useIosHome();
  const { handleRecordingToggle } = useSidebar();
  const [moments, setMoments] = useState<Moment[]>([]);
  const q = query.trim();

  useEffect(() => {
    if (!q) {
      setMoments([]);
      return;
    }
    const timer = setTimeout(() => {
      invoke<Moment[]>('api_search_moments', { query: q, speaker: null, tag: ui.tagFilter, from: null, to: null })
        .then(setMoments)
        .catch(() => setMoments([]));
    }, SEARCH_DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [q, ui.tagFilter]);

  // Esc closes the row actions.
  useEffect(() => {
    if (!openRowId) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpenRowId(null);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [openRowId, setOpenRowId]);

  const open = (s: TimelineSession, moment?: Moment) => {
    setOpenRowId(null);
    const line = moment ? `&tab=transcript&line=${encodeURIComponent(moment.lineId)}` : '';
    router.push(`/meeting-details?id=${encodeURIComponent(s.id)}${line}`);
  };

  const renderSession = (s: TimelineSession, meta: string, moment?: Moment) => (
    <div key={s.id}>
      <SessionButton
        session={s}
        meta={meta}
        snippet={moment?.text}
        selected={s.id === selectedId}
        onOpen={() => open(s, moment)}
        onActions={() => setOpenRowId(s.id)}
      />
      {openRowId === s.id && (
        <RowActions
          onTag={() => openTag(s)}
          onSend={() => openSend(s)}
          onDelete={() => askDelete(s)}
          onClose={() => setOpenRowId(null)}
        />
      )}
    </div>
  );

  // Search: sessions whose title or tag matches, plus those with a matching line.
  const matches = useMemo(() => {
    if (!q) return [];
    const needle = q.toLowerCase();
    const firstMoment = new Map<string, Moment>();
    for (const m of moments) if (!firstMoment.has(m.meetingId)) firstMoment.set(m.meetingId, m);
    return sessions
      .filter((s) => !ui.tagFilter || s.tag?.toLowerCase() === ui.tagFilter.toLowerCase())
      .filter(
        (s) =>
          s.title.toLowerCase().includes(needle) ||
          (s.tag ?? '').toLowerCase().includes(needle) ||
          firstMoment.has(s.id),
      )
      .map((s) => ({ session: s, moment: s.title.toLowerCase().includes(needle) ? undefined : firstMoment.get(s.id) }));
  }, [q, moments, sessions, ui.tagFilter]);

  if (q) {
    return (
      <>
        {matches.length > 0 && <div className={`${eyebrow} px-2 pb-1.5 pt-3.5`}>Matches</div>}
        {matches.map(({ session, moment }) => renderSession(session, sessionMeta(session), moment))}
        {matches.length === 0 && (
          <p className="px-2 py-4 font-serif text-[16px] leading-normal text-ink-muted">
            Nothing matches. Search looks for the words you type, in every session and every language.
          </p>
        )}
      </>
    );
  }

  if (loaded && sessions.length === 0 && !items.some((i) => i.kind === 'upcoming')) {
    return (
      <p className="px-2 py-4 font-serif text-[16px] leading-normal text-ink-muted">
        Nothing recorded yet. Your sessions collect here, newest first.
      </p>
    );
  }

  return (
    <>
      {items.map((item: TimelineItem) => {
        switch (item.kind) {
          case 'day':
            return (
              <div key={item.key} className={`${eyebrow} px-2 pb-1.5 pt-3.5`}>
                {item.label}
              </div>
            );
          case 'now':
            return (
              <div key={item.key} className="flex items-center gap-2 px-2 pb-1 pt-2">
                <span className="font-mono text-[10.5px] uppercase tracking-[0.12em] text-record">{item.label}</span>
                <span aria-hidden className="h-px flex-1 bg-record/45" />
              </div>
            );
          case 'month':
            return (
              <button
                key={item.key}
                type="button"
                onClick={() => toggleMonth(item.monthKey)}
                aria-expanded={!item.folded}
                className="flex w-full items-center gap-2 px-2 pb-1 pt-[18px] text-left"
              >
                <span className="text-[15px] font-bold tracking-[-0.02em] text-ink">{item.label}</span>
                <span className="font-mono text-[10.5px] uppercase tracking-[0.08em] text-ink-muted">
                  {item.count} {item.count === 1 ? 'session' : 'sessions'}
                </span>
                <ChevronDown
                  aria-hidden
                  className={`ml-auto h-[13px] w-[13px] text-ink-muted transition-transform duration-200 ${
                    item.folded ? '-rotate-90' : ''
                  }`}
                  strokeWidth={2}
                />
              </button>
            );
          case 'upcoming':
            return (
              <button
                key={item.key}
                type="button"
                onClick={handleRecordingToggle}
                className="mb-0.5 block w-full rounded-[11px] border-[0.5px] border-transparent px-3 py-[11px] text-left hover:bg-lift/50"
              >
                <span className="flex items-center gap-2">
                  <span className="flex-1 text-[14.5px] font-semibold leading-[1.3] tracking-[-0.01em] text-ink-secondary">
                    {item.event.title}
                  </span>
                  <span className="flex shrink-0 items-center gap-[5px] rounded-full border border-hairline px-[9px] py-1 text-[11.5px] font-semibold text-ink">
                    <span aria-hidden className="h-1.5 w-1.5 rounded-full bg-record" />
                    Record
                  </span>
                </span>
                <span className={`block ${rowMeta}`}>{item.meta}</span>
              </button>
            );
          case 'session':
            return renderSession(item.session, item.meta);
        }
      })}
    </>
  );
}

/**
 * Shown above Record when it cannot work fully: no microphone at all, or (Mac)
 * no system audio, so a call's far end would not be heard. Recheck after
 * granting the permission; nothing is asked of the user otherwise.
 */
function PermissionCard({ kind }: { kind: 'mac' | 'ipad' | 'other' }) {
  const { hasMicrophone, hasSystemAudio, isChecking, checkPermissions } = usePermissionCheck();
  // Coming back from System Settings: look again.
  const recheck = useRef(checkPermissions);
  recheck.current = checkPermissions;
  useEffect(() => {
    const onFocus = () => recheck.current();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, []);
  // Hide only until the first answer; a recheck keeps showing the last one.
  const answered = useRef(false);
  if (!isChecking) answered.current = true;
  if (!answered.current) return null;
  const noMic = !hasMicrophone;
  const noSystem = kind === 'mac' && !hasSystemAudio;
  if (!noMic && !noSystem) return null;
  const pane = noMic ? 'Privacy_Microphone' : 'Privacy_ScreenCapture';
  return (
    <div role="status" className="mb-2.5 rounded-[14px] border-[0.5px] border-record/30 bg-record/[0.06] px-3 py-2.5">
      <div className="text-[13.5px] font-semibold text-ink">
        {noMic ? 'No microphone available' : 'Calls will not be recorded'}
      </div>
      <p className="mt-0.5 text-[12.5px] leading-[1.45] text-ink-secondary">
        {noMic
          ? `Skjald cannot hear the room. Connect a microphone${kind === 'mac' ? ', or allow Skjald under Privacy › Microphone' : ''}.`
          : 'Only the room mic is heard. Allow Screen Recording for Skjald to capture the other side of a call.'}
      </p>
      <div className="mt-2 flex gap-3">
        {kind === 'mac' && (
          <button
            type="button"
            onClick={() => invoke('open_system_settings', { preferencePane: pane }).catch(() => {})}
            className="text-[12.5px] font-semibold text-accent hover:text-ink"
          >
            Open Settings
          </button>
        )}
        <button type="button" onClick={() => checkPermissions()} className="text-[12.5px] font-semibold text-accent hover:text-ink">
          Recheck
        </button>
      </div>
    </div>
  );
}

/**
 * The iPad/Mac sidebar (design handoff §15): the Home timeline in a 322 px
 * glass column. Header with search and tag chips; the list; Record and Import
 * at the foot, which become the running recording's timer, Pause and Stop.
 */
export function DeskSidebar({ searchRef }: { searchRef: React.RefObject<HTMLInputElement> }) {
  const router = useRouter();
  const pathname = usePathname();
  const { tags, ui, setTagFilter, setOpenRowId } = useIosHome();
  const { handleRecordingToggle } = useSidebar();
  const { openImportDialog } = useImportDialog();
  const { isRecording, isPaused, activeDuration, status } = useRecordingState();
  // Starting, stopping or saving: another recording must not begin yet.
  const busy = [
    RecordingStatus.STARTING,
    RecordingStatus.STOPPING,
    RecordingStatus.PROCESSING_TRANSCRIPTS,
    RecordingStatus.SAVING,
  ].includes(status);
  const { pauseRecording, resumeRecording, stopRecording, isStopping, isPausing, isResuming, isStartingRecording } =
    useGlobalRecordingControls();
  const seconds = useRecordingClock(activeDuration, isPaused || !isRecording);
  const [query, setQuery] = useState('');
  const [kind, setKind] = useState<'mac' | 'ipad' | 'other'>('other');
  useEffect(() => {
    const k = deviceKindNow();
    setKind(k === 'mac' ? 'mac' : k === 'ipad' ? 'ipad' : 'other');
  }, []);
  const settingsOpen = pathname.startsWith('/settings');
  const chips: (string | null)[] = [null, ...tags.map((t) => t.name)];

  return (
    <aside className="flex w-[322px] shrink-0 flex-col border-r-[0.5px] border-ink/[0.14] bg-surface-raised/[0.72] shadow-[inset_-0.5px_0_0_rgba(255,255,255,0.6)] backdrop-blur-[40px] backdrop-saturate-[1.8]">
      <div className={`flex flex-col gap-3.5 px-[18px] pb-3 ${kind === 'ipad' ? 'pt-[26px]' : 'pt-4'}`}>
        <div className="flex items-center justify-between">
          <div className="text-[19px] font-bold tracking-[-0.025em] text-ink">Skjald</div>
          <div className="flex items-center gap-2.5">
            <div className="flex items-center gap-1.5 font-mono text-[10.5px] uppercase tracking-[0.1em] text-ink-muted">
              <Lock aria-hidden className="h-[11px] w-[11px]" strokeWidth={2} />
              <span>On device</span>
            </div>
            <button
              type="button"
              onClick={() => router.push(settingsOpen ? '/' : '/settings')}
              aria-label="Settings"
              aria-pressed={settingsOpen}
              className={`flex h-7 w-7 items-center justify-center rounded-[9px] border-[0.5px] border-ink/[0.16] shadow-[inset_0_1px_0_rgba(255,255,255,0.8)] hover:border-ink/40 ${
                settingsOpen ? 'bg-ink text-surface' : 'bg-lift/60 text-ink'
              }`}
            >
              <Settings className="h-3.5 w-3.5" strokeWidth={1.8} />
            </button>
          </div>
        </div>
        <label className="flex h-[38px] items-center gap-[9px] rounded-[12px] border-[0.5px] border-ink/[0.16] bg-lift/60 px-3 shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
          <Search aria-hidden className="h-[15px] w-[15px] shrink-0 text-ink-muted" strokeWidth={1.9} />
          <input
            ref={searchRef}
            type="text"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setOpenRowId(null);
            }}
            onKeyDown={(e) => {
              if (e.key === 'Escape') setQuery('');
            }}
            placeholder="Search sessions and moments"
            aria-label="Search sessions and moments"
            className="min-w-0 flex-1 bg-transparent text-[14px] text-ink outline-none placeholder:text-ink-muted"
          />
          {kind === 'mac' && <Kbd>⌘F</Kbd>}
        </label>
        {chips.length > 1 && (
          <div className="no-scrollbar -mt-0.5 flex gap-1.5 overflow-x-auto">
            {chips.map((tag) => {
              const on = (ui.tagFilter ?? null)?.toLowerCase() === tag?.toLowerCase() || (!tag && !ui.tagFilter);
              return (
                <button
                  key={tag ?? 'all'}
                  type="button"
                  aria-pressed={on}
                  onClick={() => {
                    setTagFilter(tag);
                    setOpenRowId(null);
                  }}
                  className={`shrink-0 rounded-full border px-[11px] py-[5px] text-[12px] font-semibold hover:border-ink-muted ${
                    on ? 'border-ink bg-ink text-surface' : 'border-ink/[0.18] text-ink-secondary'
                  }`}
                >
                  {tag ?? 'All'}
                </button>
              );
            })}
          </div>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-2.5 pb-2.5 pt-1">
        <Suspense fallback={null}>
          <SidebarList query={query} />
        </Suspense>
        <div className="px-2 pb-1 pt-[18px] font-mono text-[10px] uppercase tracking-[0.1em] text-ink-muted">
          {kind === 'ipad' ? 'Hold a session · tag, send, delete' : 'Right-click a session · tag, send, delete'}
        </div>
      </div>

      <div
        className={`border-t-[0.5px] border-ink/[0.12] px-3.5 pt-3 ${kind === 'ipad' ? 'pb-[26px]' : 'pb-3.5'}`}
      >
        {[RecordingStatus.STOPPING, RecordingStatus.PROCESSING_TRANSCRIPTS, RecordingStatus.SAVING].includes(status) ? (
          // After Stop: nothing to pause or stop any more; the detail pane shows the steps.
          <button
            type="button"
            onClick={() => router.push('/')}
            className="flex w-full items-center gap-3 rounded-[14px] border-[0.5px] border-ink/[0.14] bg-lift/[0.66] px-3 py-3 text-left shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]"
          >
            <span
              aria-hidden
              className="h-3.5 w-3.5 shrink-0 animate-spin rounded-full border-[2.2px] border-accent border-r-transparent motion-reduce:animate-none"
            />
            <span className="flex-1 text-[14px] font-semibold text-ink">Saving the session…</span>
          </button>
        ) : isRecording ? (
          <div className="flex items-center gap-3 rounded-[14px] border-[0.5px] border-ink/[0.14] bg-lift/[0.66] px-3 py-[9px] shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
            {/* The timer leads back to the recording view from a session or Settings. */}
            <button
              type="button"
              onClick={() => router.push('/')}
              aria-label="Show the recording"
              className="flex flex-1 items-center gap-3 text-left"
            >
              <BlipDot className="text-record" pulsing={!isPaused} />
              <span className="font-mono text-[15px] tabular-nums text-ink">{formatClock(seconds)}</span>
            </button>
            <button
              type="button"
              onClick={isPaused ? resumeRecording : pauseRecording}
              disabled={isPausing || isResuming || isStopping}
              aria-label={isPaused ? 'Resume' : 'Pause'}
              className="flex h-[30px] w-[30px] items-center justify-center rounded-[9px] border-[0.5px] border-ink/[0.16] bg-lift/60 text-ink hover:bg-surface-raised disabled:opacity-50"
            >
              {isPaused ? (
                <Play className="h-3 w-3" fill="currentColor" strokeWidth={0} />
              ) : (
                <Pause className="h-3 w-3" fill="currentColor" strokeWidth={0} />
              )}
            </button>
            <button
              type="button"
              onClick={stopRecording}
              disabled={isStopping || isStartingRecording}
              aria-label="Stop"
              className="flex h-[30px] w-[30px] items-center justify-center rounded-[9px] bg-ink text-surface hover:bg-ink/90 disabled:opacity-60"
            >
              <Square className="h-3 w-3" fill="currentColor" strokeWidth={0} />
            </button>
          </div>
        ) : (
          <>
          {/* Linux has no permission prompts to point at. */}
          {!(kind === 'other' && typeof navigator !== 'undefined' && /Linux/.test(navigator.userAgent)) && (
            <PermissionCard kind={kind} />
          )}
          <div className="flex gap-2">
            <button
              type="button"
              onClick={handleRecordingToggle}
              disabled={isStartingRecording || busy}
              className="flex h-12 flex-1 items-center justify-center gap-2.5 rounded-[14px] bg-ink disabled:opacity-60 text-[15px] font-semibold text-surface shadow-[0_8px_22px_rgba(17,17,16,0.24),inset_0_1px_0_rgba(255,255,255,0.24),inset_0_-1px_0_rgba(0,0,0,0.4)] hover:bg-ink/90 active:scale-[0.99]"
            >
              <span aria-hidden className="h-[9px] w-[9px] rounded-full bg-record" />
              <span>Record</span>
              {kind === 'mac' && <span className="font-mono text-[10.5px] text-surface/55">⌘R</span>}
            </button>
            <button
              type="button"
              onClick={() => openImportDialog()}
              aria-label="Import an audio file"
              title="Import an audio file"
              className="flex h-12 w-12 shrink-0 items-center justify-center rounded-[14px] border-[0.5px] border-ink/[0.18] bg-lift/[0.66] text-ink shadow-[inset_0_1px_0_rgba(255,255,255,0.9)] hover:border-ink/35 hover:bg-surface-raised"
            >
              <Download className="h-[17px] w-[17px]" strokeWidth={1.9} />
            </button>
          </div>
          </>
        )}
      </div>
    </aside>
  );
}
