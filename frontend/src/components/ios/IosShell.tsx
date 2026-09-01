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

    // Session-recording lifecycle (T10): the shared handler for a Record
    // notification-action tap. Writes the intent row synchronously
    // (`record_from_ios_notification`) so the ship metric always counts
    // the tap, then hands the id + source slug to the sidebar toggle so
    // the downstream Rust `record_start_intent` promotes the pre-written
    // row instead of minting a fresh Manual-source UUID (reviewer B4/M5).
    // Falls back to a fresh toggle if the intent write failed so the
    // user's tap isn't swallowed.
    //
    // Two entry points, one handler:
    // - Foreground / background wake — `subscribeMeetingReminderActions`
    //   below fires while the JS listener is live.
    // - Cold start — the Rust listener installed from Tauri `setup()`
    //   (see `meeting_detector::notification::ios`) buffered the tap
    //   before the WebView mounted; the drain call below picks it up
    //   before we subscribe, so the tap is handled exactly once through
    //   this same path.
    const handleRecordActionTap = async (extra: {
      title?: string;
      platform?: string;
    }) => {
      let intendedMeetingId: string | null = null;
      try {
        intendedMeetingId = await invoke<string>('record_from_ios_notification', {
          meeting_title: extra.title ?? 'Meeting',
          platform: extra.platform && extra.platform !== '' ? extra.platform : null,
        });
      } catch (err) {
        console.warn('[IosShell] record_from_ios_notification failed:', err);
      }
      handleRecordingToggleRef.current({
        existingMeetingId: intendedMeetingId ?? undefined,
        intentSource: intendedMeetingId ? 'ios-notification' : undefined,
      });
    };

    // Drain cold-start buffer FIRST — before subscribing to live events —
    // so a tap forwarded from the plugin delegate during app launch (JS
    // listener not yet installed) is dispatched. Non-iOS platforms don't
    // register the command so this rejects harmlessly.
    (async () => {
      try {
        const pending = await invoke<{
          actionId: string;
          meetingTitle: string | null;
          platform: string | null;
          meetingLink: string | null;
        } | null>('take_pending_ios_notification_tap');
        if (pending && pending.actionId === MEETING_REMINDER_ACTION_RECORD) {
          await handleRecordActionTap({
            title: pending.meetingTitle ?? undefined,
            platform: pending.platform ?? undefined,
          });
        }
      } catch (err) {
        // Silent on non-iOS or command-not-registered — the drain is a
        // safety net; if the command doesn't exist, there's no buffered
        // tap to drain either.
        console.debug('[IosShell] cold-start drain skipped:', err);
      }
    })();

    subscribeMeetingReminderActions((event) => {
      if (event.actionId === MEETING_REMINDER_ACTION_RECORD) {
        // The `await` inside the async IIFE holds the OS-scheduled work
        // in-flight until the Rust command resolves — the WebView
        // environment doesn't expose a native `beginBackgroundTaskWithName`,
        // so this is the strongest in-process hold we have.
        const extra = (event.notification?.extra ?? {}) as {
          title?: string;
          platform?: string;
        };
        void handleRecordActionTap({
          title: extra.title,
          platform: extra.platform,
        });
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
