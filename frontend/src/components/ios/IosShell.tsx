'use client';

import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { usePathname, useRouter } from 'next/navigation';
import { MotionConfig } from 'framer-motion';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { IosTopNav } from './IosTopNav';
import { IosRecordBar } from './IosRecordBar';
import { IosSearchSheet } from './IosSearchSheet';
import { IosHomeProvider, useIosHome, useIosHomeSheetOpen } from './home/IosHomeContext';
import { IosHomeHeader } from './home/IosHomeHeader';
import { IosPlusSheet } from './home/IosPlusSheet';
import { IosDeleteDialog } from './home/IosDeleteDialog';
import { invoke } from '@tauri-apps/api/core';
import { outcomeReadyRoute } from '@/lib/outcomeReadyNotifications';
import { useRecordingSessionBridge } from './recording/useRecordingSessionBridge';
import { IosTagPicker } from './session/IosTagPicker';
import { IosSendSheet } from './session/IosSendSheet';
import { Destination, sessionService } from '@/services/sessionService';
import { toast } from 'sonner';
import { isIOSPhoneNow } from '@/hooks/usePlatform';
import {
  registerMeetingReminderActionType,
  scheduleCalendarReminders,
  subscribeMeetingReminderActions,
  MEETING_REMINDER_ACTION_RECORD,
} from '@/lib/calendarReminders';

/**
 * App shell for iPhone: the desktop sidebar is replaced by a top navigation bar, and
 * the recording controls it used to host move to a floating bar at the bottom.
 *
 * Pages render inside a scroll container rather than against the viewport, so their
 * `h-screen` roots are re-pointed at this container by the `.ios-shell` rule in
 * globals.css - otherwise every page would be a full viewport tall *below* the nav bar.
 */
export function IosShell({ children }: { children: React.ReactNode }) {
  return (
    // "user": framer-motion honours Reduce Motion for every sheet and swipe.
    <MotionConfig reducedMotion="user">
      <IosHomeProvider>
        <IosShellInner>{children}</IosShellInner>
      </IosHomeProvider>
    </MotionConfig>
  );
}

/**
 * Home's sheets (Plus, Tag, Send) and delete confirmation, over the whole shell.
 * The iPad/Mac shell reuses them as centred dialogs (components/desk).
 */
export function IosHomeOverlays() {
  const { sheet, closeSheet, confirmDelete, tags, refresh } = useIosHome();
  const [destinations, setDestinations] = useState<Destination[]>([]);
  useEffect(() => {
    if (sheet?.kind === 'tag')
      sessionService
        .listDestinations()
        .then(setDestinations)
        .catch(() => {});
  }, [sheet?.kind]);
  const { handleRecordingToggle } = useSidebar();
  const router = useRouter();
  return (
    <>
      <IosPlusSheet
        open={sheet?.kind === 'plus'}
        onClose={closeSheet}
        onRecord={() => {
          closeSheet();
          handleRecordingToggle();
        }}
        onImport={() => {
          closeSheet();
          router.push('/import');
        }}
      />
      <IosDeleteDialog
        title={sheet?.kind === 'delete' ? sheet.session.title : null}
        onKeep={closeSheet}
        onDelete={confirmDelete}
      />
      <IosTagPicker
        open={sheet?.kind === 'tag'}
        sessionTitle={sheet?.kind === 'tag' ? sheet.session.title : ''}
        currentTag={sheet?.kind === 'tag' ? (sheet.session.tag ?? null) : null}
        tags={tags.map((t) => t.name)}
        destinations={destinations.map((d) => ({ name: d.name, autoTag: d.auto_tag }))}
        onPick={async (tag) => {
          if (sheet?.kind !== 'tag') return;
          try {
            await sessionService.setMeetingTag(sheet.session.id, tag);
          } catch (e) {
            toast.error(e instanceof Error ? e.message : String(e));
          }
          closeSheet();
          refresh();
        }}
        onClose={closeSheet}
      />
      <IosSendSheet
        open={sheet?.kind === 'send'}
        meetingId={sheet?.kind === 'send' ? sheet.session.id : null}
        tag={sheet?.kind === 'send' ? (sheet.session.tag ?? null) : null}
        onClose={() => {
          closeSheet();
          refresh();
        }}
        onDone={() => {
          closeSheet();
          refresh();
        }}
        onShareFile={() => {
          const id = sheet?.kind === 'send' ? sheet.session.id : null;
          closeSheet();
          // iPhone has an Export screen; iPad/Mac export from the session's toolbar.
          if (id)
            router.push(
              isIOSPhoneNow()
                ? `/export?id=${encodeURIComponent(id)}`
                : `/meeting-details?id=${encodeURIComponent(id)}&export=1`,
            );
        }}
      />
    </>
  );
}

function IosShellInner({ children }: { children: React.ReactNode }) {
  const pathname = usePathname();
  const { isRecording, status } = useRecordingState();
  const { handleRecordingToggle } = useSidebar();
  const [isSearchOpen, setIsSearchOpen] = useState(false);
  const router = useRouter();
  const sheetOpen = useIosHomeSheetOpen();
  // Call interruptions, Live Activity Stop, and the Live Activity itself.
  useRecordingSessionBridge();
  // `/` hosts both Home and the live recording view; Home chrome only applies
  // while the timeline is showing (same condition as app/page.tsx).
  const isHome = pathname === '/' && (status === RecordingStatus.IDLE || status === RecordingStatus.ERROR);

  // Home's glass header overlays its list (which scrolls underneath the blur);
  // the list pads itself by the header's live height.
  const shellRef = useRef<HTMLDivElement>(null);
  const homeHeaderRef = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const header = homeHeaderRef.current;
    const shell = shellRef.current;
    if (!isHome || !header || !shell) return;
    const apply = () => shell.style.setProperty('--ios-header-h', `${header.offsetHeight}px`);
    apply();
    const observer = new ResizeObserver(apply);
    observer.observe(header);
    return () => observer.disconnect();
  }, [isHome]);

  // env(safe-area-inset-*) is always 0 unless the viewport opts into the full screen,
  // which would otherwise put the nav bar under the notch and the record bar under the
  // home indicator. Next injects the viewport tag itself, so patch it rather than
  // declaring a second one.
  useEffect(() => {
    let meta = document.querySelector<HTMLMetaElement>('meta[name="viewport"]');
    if (!meta) {
      meta = document.createElement('meta');
      meta.name = 'viewport';
      meta.content = 'width=device-width, initial-scale=1';
      document.head.appendChild(meta);
    }
    if (!meta.content.includes('viewport-fit')) {
      meta.content = `${meta.content}, viewport-fit=cover`;
    }
  }, []);

  // Meeting-reminder action buttons (Record/Ignore) - registered once. The listener always
  // calls the *latest* `handleRecordingToggle` via a ref, so it only needs to be set up a
  // single time rather than re-subscribing whenever sidebar context re-renders.
  const handleRecordingToggleRef = useRef(handleRecordingToggle);
  const routerRef = useRef(router);
  useEffect(() => {
    handleRecordingToggleRef.current = handleRecordingToggle;
    routerRef.current = router;
  }, [handleRecordingToggle, router]);

  useEffect(() => {
    let unsubscribe: (() => void) | undefined;
    let unmounted = false;
    registerMeetingReminderActionType().catch((error) => {
      console.warn('[IosShell] Failed to register meeting reminder action types:', error);
    });
    subscribeMeetingReminderActions((event) => {
      const outcomeRoute = outcomeReadyRoute(event);
      if (outcomeRoute) {
        routerRef.current.push(outcomeRoute);
      } else if (event.actionId === MEETING_REMINDER_ACTION_RECORD) {
        handleRecordingToggleRef.current();
      }
    }).then((unsub) => {
      // Unmounted before the subscription resolved: drop it now, or it leaks.
      if (unmounted) unsub();
      else unsubscribe = unsub;
    });
    return () => {
      unmounted = true;
      unsubscribe?.();
    };
  }, []);

  // No background execution on iOS (see CLAUDE.md's iOS section), so upcoming calendar
  // events can only be (re)fetched and scheduled as local notifications while the app is
  // foregrounded - on mount, and again whenever the WKWebView regains visibility after
  // being backgrounded.
  useEffect(() => {
    const schedule = () => {
      scheduleCalendarReminders().catch((error) => {
        console.warn('[IosShell] Failed to schedule calendar reminders:', error);
      });
    };
    schedule();

    // "Outcome ready" notifies only while the app is not in front (the Rust side
    // cannot see page visibility on iOS).
    const reportForeground = () =>
      invoke('set_app_foreground', { foreground: document.visibilityState === 'visible' }).catch(() => {});
    reportForeground();

    const handleVisibilityChange = () => {
      reportForeground();
      if (document.visibilityState === 'visible') {
        schedule();
      }
    };
    document.addEventListener('visibilitychange', handleVisibilityChange);
    return () => document.removeEventListener('visibilitychange', handleVisibilityChange);
  }, []);

  // The record bar belongs to the sessions screen, but stays reachable everywhere while
  // a recording is running so it can always be paused or stopped.
  // Recording (`/` while not idle) and Processing are full-bleed: no nav bar, no pill.
  // Session (/meeting-details) draws its own glass header and Send bar.
  const fullBleed =
    (pathname === '/' && !isHome) || pathname === '/processing' || pathname.startsWith('/meeting-details');
  // The pill: on Home, and on other screens while recording so it can always be
  // stopped. Hidden while a sheet is open (design handoff §2).
  const showRecordBar = (isHome || (isRecording && !fullBleed)) && !sheetOpen;

  return (
    <div ref={shellRef} className="ios-shell relative flex h-[100dvh] flex-col overflow-hidden bg-surface">
      {isHome ? (
        <IosHomeHeader ref={homeHeaderRef} onOpenSearch={() => setIsSearchOpen(true)} />
      ) : fullBleed ? null : (
        <IosTopNav />
      )}

      <main
        className={`relative flex min-h-0 flex-1 flex-col overscroll-contain ${isHome || fullBleed ? 'overflow-hidden' : 'overflow-y-auto'}`}
        style={{
          // Home pads its own scroll area (under the header, above the pill).
          paddingBottom:
            isHome || fullBleed
              ? undefined
              : showRecordBar
                ? 'calc(env(safe-area-inset-bottom) + 96px)'
                : 'env(safe-area-inset-bottom)',
        }}
      >
        {children}
      </main>

      {showRecordBar && <IosRecordBar />}

      {isSearchOpen && <IosSearchSheet onClose={() => setIsSearchOpen(false)} />}

      <IosHomeOverlays />
    </div>
  );
}
