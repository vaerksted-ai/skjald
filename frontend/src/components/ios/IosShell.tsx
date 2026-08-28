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
  MEETING_REMINDER_EXTRA_T0,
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
        // Session-recording lifecycle (T10 + T11): write the intent row
        // synchronously so the ship metric always counts the tap, even
        // if capture starts slow. The `await` inside the async IIFE
        // holds the OS-scheduled work in-flight until the Rust command
        // resolves — the WebView environment doesn't expose a native
        // `beginBackgroundTaskWithName`, so this is the strongest
        // in-process hold we have. Cold-start Swift-side wiring is the
        // real background-task guard (see meeting_detector::notification::ios).
        //
        // Routing: t=0 firings go to `record_from_meeting_start`
        // (IntentSource::MeetingStartT0, T11). All other reminder taps go
        // to `record_from_ios_notification` (IntentSource::IosNotification,
        // T10).
        const extra = (event.notification?.extra ?? {}) as {
          title?: string;
          platform?: string;
          [k: string]: unknown;
        };
        const isT0 = extra[MEETING_REMINDER_EXTRA_T0] === '1';
        const command = isT0 ? 'record_from_meeting_start' : 'record_from_ios_notification';
        const platform =
          typeof extra.platform === 'string' && extra.platform !== ''
            ? extra.platform
            : null;
        (async () => {
          let intendedMeetingId: string | null = null;
          try {
            intendedMeetingId = await invoke<string>(command, {
              meeting_title: extra.title ?? 'Meeting',
              platform,
              // record_from_meeting_start takes an extra optional
              // existing_meeting_id; the JS shell doesn't currently
              // carry one, but the Rust side treats null as "mint fresh".
              ...(isT0 ? { existing_meeting_id: null } : {}),
            });
          } catch (err) {
            console.warn(`[IosShell] ${command} failed:`, err);
          }
          // Hand the just-minted intent id to the toggle so the
          // downstream mark_capturing / mark_failed hits the same row.
          // Falls back to a fresh toggle if the intent write failed
          // (row was never created) so the user's tap isn't swallowed.
          handleRecordingToggleRef.current({
            existingMeetingId: intendedMeetingId ?? undefined,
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
