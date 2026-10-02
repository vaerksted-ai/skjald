'use client';

import React, { useEffect, useLayoutEffect, useRef } from 'react';
import { usePathname, useRouter } from 'next/navigation';
import { MotionConfig } from 'framer-motion';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import { useMeetingReminderRecord } from '@/hooks/useMeetingReminderRecord';
import { IosTopNav } from './IosTopNav';
import { IosRecordBar } from './IosRecordBar';
import { IosPageTransition } from './IosPageTransition';
import { IosHomeProvider } from './home/IosHomeContext';
import { IosHomeHeader } from './home/IosHomeHeader';
import { invoke } from '@tauri-apps/api/core';
import { outcomeReadyRoute } from '@/lib/outcomeReadyNotifications';
import { useRecordingSessionBridge } from './recording/useRecordingSessionBridge';
import {
  registerMeetingReminderActionType,
  scheduleCalendarReminders,
  subscribeMeetingReminderActions,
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

function IosShellInner({ children }: { children: React.ReactNode }) {
  const pathname = usePathname();
  const { isRecording, status } = useRecordingState();
  // Record on a meeting reminder: starts the recording for that meeting (cold launch included).
  const { onReminderAction } = useMeetingReminderRecord();
  const router = useRouter();
  // Call interruptions, Live Activity Stop, and the Live Activity itself.
  useRecordingSessionBridge();
  // `/` hosts both Home and the live recording view; Home chrome only applies
  // while the timeline is showing (same condition as app/page.tsx).
  // Home's own layer stays mounted under pushed screens, so its header follows the recording
  // state alone; `isHome` also says it is the screen in front.
  const homeIdle = status === RecordingStatus.IDLE || status === RecordingStatus.ERROR;
  const isHome = pathname === '/' && homeIdle;

  // Home's glass header overlays its list (which scrolls underneath the blur);
  // the list pads itself by the header's live height.
  const shellRef = useRef<HTMLDivElement>(null);
  const homeHeaderRef = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const header = homeHeaderRef.current;
    const shell = shellRef.current;
    if (!homeIdle || !header || !shell) return;
    const apply = () => shell.style.setProperty('--ios-header-h', `${header.offsetHeight}px`);
    apply();
    const observer = new ResizeObserver(apply);
    // Border box: the header's top padding is env(safe-area-inset-top), which only becomes
    // non-zero once viewport-fit=cover is applied (below). The default content-box
    // observation ignores padding, so the list would stay padded for a header ~47px short.
    observer.observe(header, { box: 'border-box' });
    return () => observer.disconnect();
  }, [homeIdle]);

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

  // WKWebView does not resize the layout viewport for the keyboard: it scrolls the whole
  // document to reveal the focused field, which slid the nav bar under the status bar and
  // left the safe-area gap above the keyboard. Follow the visual viewport instead: the shell
  // is exactly the visible area, so bottom-anchored bars (Ask) sit on the keyboard and
  // nothing scrolls.
  useEffect(() => {
    const vv = window.visualViewport;
    const shell = shellRef.current;
    if (!vv || !shell) return;
    const update = () => {
      const covered = Math.max(0, Math.round(window.innerHeight - vv.height - vv.offsetTop));
      const open = covered > 100;
      shell.style.setProperty('--ios-vvh', open ? `${Math.round(vv.height)}px` : '100dvh');
      shell.style.setProperty('--ios-vvtop', open ? `${Math.round(vv.offsetTop)}px` : '0px');
      shell.style.setProperty('--ios-safe-bottom', open ? '0px' : 'env(safe-area-inset-bottom)');
      if (open && (window.scrollY !== 0 || window.scrollX !== 0)) window.scrollTo(0, 0);
    };
    update();
    vv.addEventListener('resize', update);
    vv.addEventListener('scroll', update);
    return () => {
      vv.removeEventListener('resize', update);
      vv.removeEventListener('scroll', update);
    };
  }, []);

  // Meeting-reminder action buttons (Record/Ignore) - registered once. The listener always
  // calls the *latest* handler via a ref, so it only needs to be set up a single time rather
  // than re-subscribing whenever the context re-renders.
  const onReminderActionRef = useRef(onReminderAction);
  const routerRef = useRef(router);
  useEffect(() => {
    onReminderActionRef.current = onReminderAction;
    routerRef.current = router;
  }, [onReminderAction, router]);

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
      } else {
        onReminderActionRef.current(event);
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
  const showRecordBar = (isHome || (isRecording && !fullBleed));

  return (
    <div
      ref={shellRef}
      className="ios-shell relative flex flex-col overflow-hidden bg-page"
      style={{ height: 'var(--ios-vvh, 100dvh)', transform: 'translateY(var(--ios-vvtop, 0px))' }}
    >
      {!isHome && !fullBleed && <IosTopNav />}

      <main className="relative min-h-0 flex-1 overflow-hidden">
        <IosPageTransition
          pathname={pathname}
          scrollable={!(isHome || fullBleed)}
          // Home's glow and header ride inside Home's layer, so they slide with it.
          homeChrome={
            homeIdle ? (
              <>
                <div aria-hidden className="ambient-glow" />
                <IosHomeHeader ref={homeHeaderRef} />
              </>
            ) : undefined
          }
          // Home pads its own scroll area (under the header, above the pill).
          paddingBottom={
            isHome || fullBleed
              ? undefined
              : showRecordBar
                ? 'calc(env(safe-area-inset-bottom) + 96px)'
                : 'env(safe-area-inset-bottom)'
          }
        >
          {children}
        </IosPageTransition>
      </main>

      {showRecordBar && <IosRecordBar />}

    </div>
  );
}
