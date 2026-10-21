'use client';

import React, { useEffect, useRef } from 'react';
import { usePathname, useRouter } from 'next/navigation';
import { MotionConfig } from 'framer-motion';
import { AlertCircle, Loader2, RefreshCw } from 'lucide-react';
import { useUpdateCheckContext } from '@/components/UpdateCheckProvider';
import { updateChip } from '@/lib/updateState';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { recordingSession } from '@/lib/recordingSession';
import { useRecordingClock } from '@/components/ios/recording/recordingUi';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { useOutcomeReadyNotifications } from '@/hooks/useOutcomeReadyNotifications';
import { deviceKindNow } from '@/hooks/usePlatform';
import { IosHomeProvider, useIosHome } from '@/components/ios/home/IosHomeContext';
import { PresentationProvider } from '@/components/ios/presentation';
import { useRecordingSessionBridge } from '@/components/ios/recording/useRecordingSessionBridge';
import { DeskSidebar } from './DeskSidebar';
import { DESK_EVENTS, useDeskKind } from './deskUi';

/** True while typing, so Space and the letter shortcuts stay with the field. */
function isEditable(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el) return false;
  return el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName);
}

/** A dialog, confirmation or popover is open (Radix popovers are role=dialog, Share's included); shortcuts must not act behind it. */
function dialogOpen(): boolean {
  return document.querySelector('[role="dialog"], [role="alertdialog"]') !== null;
}

/** A recording is being started or saved: Record must not begin another. */
const BUSY = new Set<RecordingStatus>([
  RecordingStatus.STARTING,
  RecordingStatus.STOPPING,
  RecordingStatus.PROCESSING_TRANSCRIPTS,
  RecordingStatus.SAVING,
]);

/**
 * Keyboard (design handoff §15, Mac): ⌘R record/stop · ⌘M mark · ⌘F search ·
 * ⌘E export · ⌘↩ send to default · ⇧⌘S share · ⌘T tag ·
 * ⌘I import · ⌘, settings · Space pause/play. Ctrl stands in for ⌘ off the Mac.
 *
 * While typing only ⌘F and ⌘, act (⌘↩ in a note must never send the outcome),
 * and nothing that opens or sends acts behind an open dialog (⇧⌘S too). Space is only
 * taken when something handles it, so it still scrolls and presses buttons.
 */
function useDeskShortcuts(searchRef: React.RefObject<HTMLInputElement>) {
  const router = useRouter();
  const { isRecording, isPaused, status, activeDuration } = useRecordingState();
  const { handleRecordingToggle } = useSidebar();
  const { openImportDialog } = useImportDialog();
  const { stopRecording, pauseRecording, resumeRecording } = useGlobalRecordingControls();
  const seconds = useRecordingClock(activeDuration, isPaused || !isRecording);
  const { search, setSearch } = useIosHome();
  const openSearch = () => {
    if (search === null) setSearch('');
  };
  const now = { isRecording, isPaused, status, seconds, handleRecordingToggle, openImportDialog, stopRecording, pauseRecording, resumeRecording, router, openSearch };
  const latest = useRef(now);
  latest.current = now;

  useEffect(() => {
    const kind = deviceKindNow();
    const apple = kind === 'mac' || kind === 'ipad';
    const onKey = (e: KeyboardEvent) => {
      const s = latest.current;
      const mod = apple ? e.metaKey : e.ctrlKey;
      const typing = isEditable(e.target);

      if (!mod) {
        if (e.key !== ' ' || e.repeat || typing || dialogOpen()) return;
        if ((e.target as HTMLElement)?.closest?.('button, a, [role="button"], [role="tab"], [role="switch"]')) return;
        if (s.isRecording) {
          e.preventDefault();
          if (s.isPaused) s.resumeRecording();
          else s.pauseRecording();
          return;
        }
        // The session's player takes Space when it has something to play.
        const handledByPage = !window.dispatchEvent(new CustomEvent(DESK_EVENTS.playPause, { cancelable: true }));
        if (handledByPage) e.preventDefault();
        return;
      }
      if (e.altKey && e.shiftKey) return;
      const fire = (name: string, detail?: unknown) => window.dispatchEvent(new CustomEvent(name, { detail }));
      if (e.altKey || e.shiftKey) {
        // ⇧⌘S share. By key code: ⌥ changes the character a key types.
        if (typing || dialogOpen()) return;
        if (e.shiftKey && e.code === 'KeyS') {
          e.preventDefault();
          fire(DESK_EVENTS.share);
        }
        return;
      }
      const key = e.key.toLowerCase();
      if (typing && key !== 'f' && key !== ',') return;
      if (dialogOpen() && ['enter', 't', 'e', 'i', 'r'].includes(key)) return;
      switch (key) {
        case 'r':
          e.preventDefault();
          if (s.isRecording) s.stopRecording();
          else if (!BUSY.has(s.status)) s.handleRecordingToggle();
          break;
        case 'f':
          e.preventDefault();
          // The field is opened by this; a field that is already open just takes focus.
          s.openSearch();
          requestAnimationFrame(() => {
            searchRef.current?.focus();
            searchRef.current?.select();
          });
          break;
        case 'e':
          e.preventDefault();
          fire(DESK_EVENTS.exportSession);
          break;
        case 'enter':
          e.preventDefault();
          fire(DESK_EVENTS.sendDefault);
          break;
        case 't':
          e.preventDefault();
          fire(DESK_EVENTS.tagSession);
          break;
        case 'i':
          e.preventDefault();
          s.openImportDialog();
          break;
        case ',':
          e.preventDefault();
          s.router.push('/settings');
          break;
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [searchRef]);
}

/**
 * Mac window chrome: with `titleBarStyle: Overlay` (tauri.macos.conf.json) the
 * traffic lights sit on this 48 px bar, flat on the ground, which also drags the
 * window. No shortcut hints: ⌘R is on the Record pill, the rest are unlabelled.
 */
function MacTitleBar() {
  return (
    <div data-tauri-drag-region className="relative z-40 flex h-12 shrink-0 select-none items-center justify-end px-4">
      <UpdateChip />
    </div>
  );
}

/**
 * The update, in the title bar: downloading (it happens in the background),
 * then "Restart to update". Restart is held while a recording runs.
 */
function UpdateChip() {
  const { state, restart, retry } = useUpdateCheckContext();
  const { isRecording } = useRecordingState();
  const chip = updateChip(state, isRecording);
  if (!chip) return null;
  const ready = chip.action === 'restart' && !chip.disabled;
  return (
    <button
      type="button"
      title={chip.hint}
      aria-label={`${chip.label}. ${chip.hint}`}
      disabled={chip.disabled}
      onClick={() => void (chip.action === 'restart' ? restart() : retry())}
      className={`inline-flex h-7 items-center gap-1.5 rounded-full px-3 text-[12px] font-semibold focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:cursor-default ${
        ready ? 'bg-sunset text-on-sunset' : 'glass text-lede'
      }`}
    >
      {chip.action === 'restart' ? (
        <RefreshCw aria-hidden className="h-3.5 w-3.5" />
      ) : chip.action === 'none' ? (
        <Loader2 aria-hidden className="h-3.5 w-3.5 animate-spin" />
      ) : (
        <AlertCircle aria-hidden className="h-3.5 w-3.5" />
      )}
      {chip.label}
    </button>
  );
}

/**
 * A recording can start away from the recording screen (tray, meeting
 * detector, a calendar reminder). Its consent card lives on that screen, so
 * show it: the prototype puts the recording in the detail pane.
 */
function useShowRecordingWhenStarted() {
  const router = useRouter();
  const pathname = usePathname();
  const { isRecording } = useRecordingState();
  const was = useRef(isRecording);
  useEffect(() => {
    if (isRecording && !was.current && pathname !== '/') router.push('/');
    was.current = isRecording;
  }, [isRecording, pathname, router]);
}

function DeskShellInner({ children }: { children: React.ReactNode }) {
  const searchRef = useRef<HTMLInputElement>(null);
  useShowRecordingWhenStarted();
  const kind = useDeskKind();
  useDeskShortcuts(searchRef);
  // iPad: call interruptions and the Live Activity (no-ops on the Mac).
  useRecordingSessionBridge();
  useOutcomeReadyNotifications();

  return (
    <div className="relative flex h-screen flex-col overflow-hidden bg-page text-fg">
      <div aria-hidden className="ambient-glow ambient-glow-desk" />
      {kind === 'mac' && <MacTitleBar />}
      <div className="flex min-h-0 flex-1">
        <DeskSidebar searchRef={searchRef} kind={kind} />
        {/* Dialogs render inside this pane, over the detail and not the sidebar
            (design prototype). `desk-shell` re-points the pages' h-screen roots. */}
        <main
          className={`desk-shell relative flex min-w-0 flex-1 flex-col overflow-hidden ${
            kind === 'mac' ? 'glass mb-3 mr-3 !rounded-[14px]' : ''
          }`}
        >
          {children}
        </main>
      </div>
    </div>
  );
}

/**
 * App shell for iPad and Mac (design handoff §15): the Home timeline in a
 * glass sidebar, the session (or recording, or settings) as the detail. The
 * iPhone's sheets are reused, presented as centred cards.
 */
export function DeskShell({ children }: { children: React.ReactNode }) {
  return (
    <MotionConfig reducedMotion="user">
      <PresentationProvider value="dialog">
        <IosHomeProvider>
          <DeskShellInner>{children}</DeskShellInner>
        </IosHomeProvider>
      </PresentationProvider>
    </MotionConfig>
  );
}
