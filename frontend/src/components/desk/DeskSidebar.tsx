'use client';

import React, { Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { usePathname, useRouter, useSearchParams } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { ChevronDown, Pause, Play, Search, Settings, Square, Upload } from 'lucide-react';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { usePermissionCheck } from '@/hooks/usePermissionCheck';
import { callAudioRowState } from '@/lib/recordingSettings';
import { permissionService, type CallAudioPermission } from '@/services/permissionService';
import { sessionMeta, TimelineItem, TimelineSession } from '@/lib/timeline';
import { useIosHome } from '@/components/ios/home/IosHomeContext';
import { BlipDot, formatClock, useRecordingClock } from '@/components/ios/recording/recordingUi';
import { DeskKind, deskReducedTransparency, Kbd } from './deskUi';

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
  // Compact as drawn; the invisible ::before lifts each hit area to 44 px tall for touch.
  const btn =
    'relative min-w-[44px] rounded-[9px] px-[11px] py-1.5 text-[12px] font-semibold before:absolute before:inset-x-0 before:-inset-y-[7px]';
  return (
    <div className="flex gap-1.5 px-1 pb-2 pt-0.5 animate-in fade-in duration-150">
      <button
        type="button"
        onClick={onTag}
        autoFocus
        className={`${btn} border-[0.5px] border-ink/20 bg-lift/70 text-ink hover:bg-paper`}
      >
        Tag
      </button>
      <button type="button" onClick={onSend} className={`${btn} bg-ink text-paper hover:bg-ink/90`}>
        Send
      </button>
      <button type="button" onClick={onDelete} className={`${btn} bg-signal text-paper hover:opacity-90`}>
        Delete
      </button>
      <button
        type="button"
        onClick={onClose}
        aria-label="Close"
        className="relative ml-auto self-center font-mono text-[10px] text-ink-muted before:absolute before:-inset-x-3 before:-inset-y-3.5 hover:text-ink"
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
          ? 'border-ink/[0.14] bg-lift/[0.78] shadow-[0_2px_8px_rgba(32,31,27,0.08),inset_0_1px_0_rgba(255,255,255,0.9)]'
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
        No sessions yet. What you record or import lands here, newest first.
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
                <span className="font-mono text-[10.5px] uppercase tracking-[0.12em] text-signal">{item.label}</span>
                <span aria-hidden className="h-px flex-1 bg-signal/45" />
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
                    <span aria-hidden className="h-1.5 w-1.5 rounded-full bg-signal" />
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
 * Shown above Record when it cannot work fully: no microphone at all, or (Mac) no permission to
 * record system audio, so a call's far end would not be heard. That permission is macOS's
 * "System Audio Recording", read from the core, not Screen Recording. Both are read again when
 * the window regains focus, because the answer is given in another window; nothing is asked of
 * the person otherwise.
 */
function PermissionCard({ kind }: { kind: 'mac' | 'ipad' | 'other' }) {
  const { hasMicrophone, isChecking, checkPermissions } = usePermissionCheck();
  const [callAudio, setCallAudio] = useState<CallAudioPermission | null>(null);
  const [asking, setAsking] = useState(false);
  const readCallAudio = useCallback(() => {
    if (kind !== 'mac') return;
    permissionService
      .getCallAudio()
      .then(setCallAudio)
      .catch((error) => console.error('Failed to read the call audio permission:', error));
  }, [kind]);
  useEffect(() => {
    readCallAudio();
  }, [readCallAudio]);
  // Coming back from System Settings: look again.
  const recheck = useRef(() => {});
  recheck.current = () => {
    void checkPermissions();
    readCallAudio();
  };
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
  const systemState = kind === 'mac' ? callAudioRowState(callAudio) : 'hidden';
  const noSystem = systemState === 'allow' || systemState === 'open-settings';
  if (!noMic && !noSystem) return null;

  const askSystemAudio = async () => {
    setAsking(true);
    try {
      // Raises the system prompt; if it was refused before, opens System Settings instead.
      setCallAudio(await permissionService.requestCallAudio());
    } catch (error) {
      console.error('Failed to request the call audio permission:', error);
    } finally {
      setAsking(false);
    }
  };
  const linkButton =
    'inline-flex min-h-11 items-center text-[12.5px] font-semibold text-accent hover:text-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50';

  return (
    <div role="status" className="mb-2.5 rounded-[14px] border-[0.5px] border-signal/30 bg-signal/[0.06] px-3 pb-0.5 pt-2.5">
      <div className="text-[13.5px] font-semibold text-ink">
        {noMic ? 'No microphone available' : 'Calls will not be recorded'}
      </div>
      <p className="mt-0.5 text-[12.5px] leading-[1.45] text-ink-secondary">
        {noMic
          ? `Skjald cannot hear the room. Connect a microphone${kind === 'mac' ? ', or allow Skjald under Privacy › Microphone' : ''}.`
          : systemState === 'allow'
            ? 'Only the room mic is heard. Allow system audio for Skjald to capture the other side of a call.'
            : 'Only the room mic is heard. System audio is off for Skjald; turn it on in System Settings to capture the other side of a call.'}
      </p>
      <div className="mt-1 flex gap-4">
        {noMic && kind === 'mac' && (
          <button
            type="button"
            onClick={() => invoke('open_system_settings', { preferencePane: 'Privacy_Microphone' }).catch(() => {})}
            className={linkButton}
          >
            Open System Settings
          </button>
        )}
        {!noMic && (
          <button type="button" onClick={() => void askSystemAudio()} disabled={asking} className={linkButton}>
            {systemState === 'allow' ? 'Allow system audio' : 'Open System Settings'}
          </button>
        )}
        <button type="button" onClick={() => recheck.current()} className={linkButton}>
          Recheck
        </button>
      </div>
    </div>
  );
}

/** The floating Record button is 48 px; with the fade above it the list needs this much room. */
const DOCK_MIN_PAD = 96;

/**
 * The iPad/Mac sidebar (design handoff v4): the Home timeline in a 322 px glass
 * column, floating on iPad and full height on the Mac. Header with the Import and
 * Settings capsule, search and tag chips; the list scrolls under a fade with Record
 * floating over it, which becomes the running recording's timer, Pause and Stop.
 */
export function DeskSidebar({
  searchRef,
  kind,
}: {
  searchRef: React.RefObject<HTMLInputElement>;
  kind: DeskKind;
}) {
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
  const mac = kind === 'mac';
  const ipad = kind === 'ipad';
  const settingsOpen = pathname.startsWith('/settings');
  const chips: (string | null)[] = [null, ...tags.map((t) => t.name)];

  // The permission card can make the floating dock taller than Record alone; keep the
  // list's last row clear of it.
  const dockRef = useRef<HTMLDivElement>(null);
  const [dockHeight, setDockHeight] = useState(DOCK_MIN_PAD);
  useEffect(() => {
    const el = dockRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const measure = () => setDockHeight(Math.max(DOCK_MIN_PAD, Math.ceil(el.offsetHeight)));
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  // Controls are compact as drawn; the invisible ::before lifts each hit area to 44 px.
  const capsuleButton =
    'press relative flex h-[34px] items-center justify-center rounded-full text-[13px] font-semibold before:absolute before:inset-x-0 before:-inset-y-[5px]';

  return (
    <aside
      className={`relative flex w-[322px] shrink-0 flex-col overflow-hidden bg-surface/[0.72] shadow-[inset_-0.5px_0_0_rgba(255,255,255,0.6)] backdrop-blur-[40px] backdrop-saturate-[1.8] ${deskReducedTransparency} ${
        mac ? 'border-r-[0.5px] border-ink/[0.14]' : 'm-2 rounded-[22px] border-[0.5px] border-ink/[0.14]'
      }`}
    >
      <div className={`flex flex-col gap-3.5 px-[18px] pb-3 ${ipad ? 'pt-[26px]' : 'pt-4'}`}>
        <div className="flex items-center justify-between">
          <div className="text-[19px] font-bold tracking-[-0.025em] text-ink">Skjald</div>
          <div className="glass flex items-center gap-0.5 p-0.5">
            <button
              type="button"
              onClick={() => openImportDialog()}
              aria-label="Import an audio file"
              title={mac ? 'Import an audio file (⌘I)' : 'Import an audio file'}
              className={`${capsuleButton} gap-[7px] px-3 text-ink hover:bg-lift/70`}
            >
              <Upload aria-hidden className="h-3.5 w-3.5" strokeWidth={1.9} />
              <span>Import</span>
            </button>
            <button
              type="button"
              onClick={() => router.push(settingsOpen ? '/' : '/settings')}
              aria-label="Settings"
              title={mac ? 'Settings (⌘,)' : 'Settings'}
              aria-pressed={settingsOpen}
              className={`${capsuleButton} w-[34px] before:-left-px before:-right-[9px] ${
                settingsOpen ? 'bg-ink text-paper' : 'text-ink hover:bg-lift/70'
              }`}
            >
              <Settings aria-hidden className="h-[15px] w-[15px]" strokeWidth={1.8} />
            </button>
          </div>
        </div>
        <label className="relative flex h-[38px] items-center gap-[9px] rounded-[12px] border-[0.5px] border-ink/[0.16] bg-lift/60 px-3 shadow-[inset_0_1px_0_rgba(255,255,255,0.9)] before:absolute before:inset-x-0 before:-inset-y-[3px]">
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
          {mac && <Kbd>⌘F</Kbd>}
        </label>
        {chips.length > 1 && (
          // The padding is the chips' touch margin (44 px hit areas); the negative margins give it back.
          <div className="no-scrollbar -mb-[7px] -mt-[9px] flex gap-1.5 overflow-x-auto py-[7px]">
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
                  className={`relative shrink-0 rounded-full border px-[11px] py-[5px] text-[12px] font-semibold before:absolute before:inset-x-0 before:-inset-y-[7px] hover:border-ink-muted ${
                    on ? 'border-ink bg-ink text-paper' : 'border-ink/[0.18] text-ink-secondary'
                  }`}
                >
                  {tag ?? 'All'}
                </button>
              );
            })}
          </div>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-2.5 pt-1" style={{ paddingBottom: dockHeight }}>
        <Suspense fallback={null}>
          <SidebarList query={query} />
        </Suspense>
        <div className="px-2 pb-1 pt-[18px] font-mono text-[10px] uppercase tracking-[0.1em] text-ink-muted">
          {ipad ? 'Hold a session · tag, send, delete' : 'Right-click a session · tag, send, delete'}
        </div>
      </div>

      {/* Record floats over the list, which scrolls under this fade. */}
      <div
        ref={dockRef}
        className={`pointer-events-none absolute inset-x-0 bottom-0 z-[5] px-3.5 pt-[26px] [background:linear-gradient(to_top,rgb(var(--surface)/0.85)_30%,rgb(var(--surface)/0))] ${
          ipad ? 'pb-[26px]' : 'pb-3.5'
        }`}
      >
        <div className="pointer-events-auto">
          {[RecordingStatus.STOPPING, RecordingStatus.PROCESSING_TRANSCRIPTS, RecordingStatus.SAVING].includes(status) ? (
            // After Stop: nothing to pause or stop any more; the detail pane shows the steps.
            <button
              type="button"
              onClick={() => router.push('/')}
              className="flex min-h-[48px] w-full items-center gap-3 rounded-[14px] border-[0.5px] border-ink/[0.14] bg-lift/[0.66] px-3 py-3 text-left shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]"
            >
              <span
                aria-hidden
                className="h-3.5 w-3.5 shrink-0 animate-spinner rounded-full border-[2.2px] border-accent border-r-transparent"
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
                className="flex min-h-[44px] flex-1 items-center gap-3 text-left"
              >
                <BlipDot className="text-signal" pulsing={!isPaused} />
                <span className="font-mono text-[15px] tabular-nums text-ink">{formatClock(seconds)}</span>
              </button>
              <button
                type="button"
                onClick={isPaused ? resumeRecording : pauseRecording}
                disabled={isPausing || isResuming || isStopping}
                aria-label={isPaused ? 'Resume' : 'Pause'}
                className="press relative flex h-9 w-9 items-center justify-center rounded-[9px] border-[0.5px] border-ink/[0.16] bg-lift/60 text-ink before:absolute before:-inset-1 hover:bg-surface disabled:opacity-50"
              >
                {isPaused ? (
                  <Play aria-hidden className="h-3 w-3" fill="currentColor" strokeWidth={0} />
                ) : (
                  <Pause aria-hidden className="h-3 w-3" fill="currentColor" strokeWidth={0} />
                )}
              </button>
              <button
                type="button"
                onClick={stopRecording}
                disabled={isStopping || isStartingRecording}
                aria-label="Stop"
                className="press relative flex h-9 w-9 items-center justify-center rounded-[9px] bg-ink text-paper before:absolute before:-inset-1 hover:bg-ink-hover disabled:opacity-60"
              >
                <Square aria-hidden className="h-3 w-3" fill="currentColor" strokeWidth={0} />
              </button>
            </div>
          ) : (
            <>
              {/* Linux has no permission prompts to point at. */}
              {!(kind === 'other' && typeof navigator !== 'undefined' && /Linux/.test(navigator.userAgent)) && (
                <PermissionCard kind={kind} />
              )}
              <button
                type="button"
                onClick={handleRecordingToggle}
                disabled={isStartingRecording || busy}
                className="flex h-12 w-full items-center justify-center gap-2.5 rounded-[14px] bg-ink text-[15px] font-semibold text-paper shadow-[0_8px_22px_rgba(32,31,27,0.24),inset_0_1px_0_rgba(255,255,255,0.24),inset_0_-1px_0_rgba(0,0,0,0.4)] hover:bg-ink-hover active:scale-[0.99] disabled:opacity-60"
              >
                <span aria-hidden className="h-[9px] w-[9px] rounded-full bg-signal" />
                <span>Record</span>
                {mac && <span className="font-mono text-[10.5px] text-paper/55">⌘R</span>}
              </button>
            </>
          )}
        </div>
      </div>
    </aside>
  );
}
