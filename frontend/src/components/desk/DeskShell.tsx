'use client';

import React, { useEffect, useRef } from 'react';
import { usePathname, useRouter } from 'next/navigation';
import { MotionConfig } from 'framer-motion';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { recordingSession } from '@/lib/recordingSession';
import { useRecordingClock } from '@/components/ios/recording/recordingUi';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { useOutcomeReadyNotifications } from '@/hooks/useOutcomeReadyNotifications';
import { deviceKindNow } from '@/hooks/usePlatform';
import { IosHomeProvider } from '@/components/ios/home/IosHomeContext';
import { IosHomeOverlays } from '@/components/ios/IosShell';
import { PresentationProvider } from '@/components/ios/presentation';
import { useRecordingSessionBridge } from '@/components/ios/recording/useRecordingSessionBridge';
import { DeskSidebar } from './DeskSidebar';
import { DESK_EVENTS, deskReducedTransparency, useDeskKind } from './deskUi';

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
 * ⌘E export · ⌘↩ send to default · ⇧⌘S share · ⌥⌘I details · ⌘T tag ·
 * ⌘I import · ⌘, settings · Space pause/play. Ctrl stands in for ⌘ off the Mac.
 *
 * While typing only ⌘F and ⌘, act (⌘↩ in a note must never send the outcome),
 * and nothing that opens or sends acts behind an open dialog (⇧⌘S and ⌥⌘I too). Space is only
 * taken when something handles it, so it still scrolls and presses buttons.
 */
function useDeskShortcuts(searchRef: React.RefObject<HTMLInputElement>) {
  const router = useRouter();
  const { isRecording, isPaused, status, activeDuration } = useRecordingState();
  const { handleRecordingToggle } = useSidebar();
  const { openImportDialog } = useImportDialog();
  const { stopRecording, pauseRecording, resumeRecording } = useGlobalRecordingControls();
  const seconds = useRecordingClock(activeDuration, isPaused || !isRecording);
  const now = { isRecording, isPaused, status, seconds, handleRecordingToggle, openImportDialog, stopRecording, pauseRecording, resumeRecording, router };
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
        // ⌥⌘I details, ⇧⌘S share. By key code: ⌥ changes the character a key types.
        if (typing || dialogOpen()) return;
        if (e.altKey && e.code === 'KeyI') {
          e.preventDefault();
          fire(DESK_EVENTS.details);
        } else if (e.shiftKey && e.code === 'KeyS') {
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
        case 'm':
          if (s.isRecording) {
            e.preventDefault();
            // Marked here, from any screen; the recording screen only shows feedback.
            recordingSession.mark(s.seconds);
            fire(DESK_EVENTS.mark, { t: s.seconds });
          }
          break;
        case 'f':
          e.preventDefault();
          searchRef.current?.focus();
          searchRef.current?.select();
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
 * traffic lights sit on this 44 px glass bar, which also drags the window.
 */
function MacTitleBar() {
  return (
    <div
      data-tauri-drag-region
      className={`relative z-40 flex h-11 shrink-0 select-none items-center gap-4 border-b-[0.5px] border-ink/[0.16] bg-paper/[0.72] pl-[88px] pr-4 shadow-[inset_0_0.5px_0_rgba(255,255,255,0.85)] backdrop-blur-[30px] backdrop-saturate-[1.8] ${deskReducedTransparency}`}
    >
      <div data-tauri-drag-region className="text-[13px] font-semibold text-ink-secondary">
        Skjald
      </div>
      <div
        data-tauri-drag-region
        className="ml-auto flex items-center gap-3.5 font-mono text-[10px] uppercase tracking-[0.1em] text-ink-muted"
      >
        <span data-tauri-drag-region>⌘R record</span>
        <span data-tauri-drag-region>⌘I import</span>
        <span data-tauri-drag-region>⌘, settings</span>
      </div>
    </div>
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
    <div className="flex h-screen flex-col overflow-hidden bg-paper text-ink">
      {kind === 'mac' && <MacTitleBar />}
      <div className="flex min-h-0 flex-1">
        <DeskSidebar searchRef={searchRef} kind={kind} />
        {/* Dialogs render inside this pane, over the detail and not the sidebar
            (design prototype). `desk-shell` re-points the pages' h-screen roots. */}
        <main className="desk-shell relative flex min-w-0 flex-1 flex-col overflow-hidden">
          {children}
          <IosHomeOverlays />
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
