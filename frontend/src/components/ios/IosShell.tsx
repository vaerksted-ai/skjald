'use client';

import React, { useEffect, useRef, useState } from 'react';
import { usePathname } from 'next/navigation';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { IosTopNav } from './IosTopNav';
import { IosRecordBar } from './IosRecordBar';
import { IosSearchSheet } from './IosSearchSheet';
import { invoke } from '@tauri-apps/api/core';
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
  const pathname = usePathname();
  const { isRecording } = useRecordingState();
  const { handleRecordingToggle } = useSidebar();
  const [isSearchOpen, setIsSearchOpen] = useState(false);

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
  useEffect(() => {
    handleRecordingToggleRef.current = handleRecordingToggle;
  }, [handleRecordingToggle]);

  useEffect(() => {
    let unsubscribe: (() => void) | undefined;
    registerMeetingReminderActionType().catch((error) => {
      console.warn('[IosShell] Failed to register meeting reminder action types:', error);
    });
    subscribeMeetingReminderActions((event) => {
      if (event.actionId === MEETING_REMINDER_ACTION_RECORD) {
        // Session-recording lifecycle (T10): write the intent row
        // synchronously so the ship metric always counts the tap, even
        // if capture starts slow. The `await` inside the async IIFE
        // holds the OS-scheduled work in-flight until the Rust command
        // resolves — the WebView environment doesn't expose a native
        // `beginBackgroundTaskWithName`, so this is the strongest
        // in-process hold we have. Cold-start Swift-side wiring is the
        // real background-task guard (see meeting_detector::notification::ios).
        const extra = (event.notification?.extra ?? {}) as {
          title?: string;
          platform?: string;
        };
        (async () => {
          let intendedMeetingId: string | null = null;
          try {
            intendedMeetingId = await invoke<string>(
              'record_from_ios_notification',
              {
                meeting_title: extra.title ?? 'Meeting',
                platform: extra.platform && extra.platform !== '' ? extra.platform : null,
              },
            );
          } catch (err) {
            console.warn('[IosShell] record_from_ios_notification failed:', err);
          }
          // Hand the intent id AND the source slug to the toggle so the
          // downstream Rust `record_start_intent` promotes the pre-written
          // row rather than mint a fresh Manual-source UUID (reviewer B4/M5:
          // both id and source must be threaded through, else T2's
          // source-mismatch check rejects the second transition_to_intended
          // call and mark_failed lands on the wrong row on mic-denial).
          // Falls back to a fresh toggle if the intent write failed (row
          // was never created) so the user's tap isn't swallowed.
          handleRecordingToggleRef.current({
            existingMeetingId: intendedMeetingId ?? undefined,
            intentSource: intendedMeetingId ? 'ios-notification' : undefined,
          });
        })();
      }
    }).then((unsub) => {
      unsubscribe = unsub;
    });
    return () => unsubscribe?.();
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

    const handleVisibilityChange = () => {
      if (document.visibilityState === 'visible') {
        schedule();
      }
    };
    document.addEventListener('visibilitychange', handleVisibilityChange);
    return () => document.removeEventListener('visibilitychange', handleVisibilityChange);
  }, []);

  // The record bar belongs to the sessions screen, but stays reachable everywhere while
  // a recording is running so it can always be paused or stopped.
  const showRecordBar = pathname === '/' || isRecording;

  return (
    <div className="ios-shell relative flex h-[100dvh] flex-col overflow-hidden bg-background">
      <IosTopNav onOpenSearch={() => setIsSearchOpen(true)} />

      <main
        className="relative min-h-0 flex-1 overflow-y-auto overscroll-contain"
        style={{
          paddingBottom: showRecordBar
            ? 'calc(env(safe-area-inset-bottom) + 96px)'
            : 'env(safe-area-inset-bottom)',
        }}
      >
        {children}
      </main>

      {showRecordBar && <IosRecordBar />}

      {isSearchOpen && <IosSearchSheet onClose={() => setIsSearchOpen(false)} />}
    </div>
  );
}
