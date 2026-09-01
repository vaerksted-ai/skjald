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

    // Session-recording lifecycle (T10 + T11): shared handler for a Record
    // notification-action tap. Writes the intent row synchronously so the
    // ship metric always counts the tap, then hands the id to the sidebar
    // toggle so the downstream Rust `record_start_intent` promotes the
    // pre-written row instead of minting a fresh Manual-source UUID.
    // Falls back to a fresh toggle if the intent write failed so the
    // user's tap isn't swallowed.
    //
    // Routing: t=0 firings go to `record_from_meeting_start`
    // (IntentSource::MeetingStartT0, T11). All other reminder taps go to
    // `record_from_ios_notification` (IntentSource::IosNotification, T10).
    // When the same user taps both the 15-min reminder and the t=0
    // reminder for a single event, T10 mints an intent row and stashes
    // its id in sessionStorage keyed by `eventStartMs`; T11 reads it and
    // passes as `existing_meeting_id` so StateStore promotes the same
    // row instead of minting a second one.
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
      eventStartMs?: string;
      isT0?: boolean;
    }) => {
      const command = extra.isT0
        ? 'record_from_meeting_start'
        : 'record_from_ios_notification';
      const platform =
        typeof extra.platform === 'string' && extra.platform !== ''
          ? extra.platform
          : null;
      const stashKey = extra.eventStartMs
        ? `sr:intent:${extra.eventStartMs}`
        : null;
      // T11 promote path: read T10's minted id (if any) for this event.
      // sessionStorage is per-WebView-session so a cold-start tap between
      // the 15-min tap and t=0 will fall to null and mint a fresh row —
      // the Rust promote-if-exists in `record_from_meeting_start` handles
      // that acceptable degradation.
      const existingMeetingId =
        extra.isT0 && stashKey ? sessionStorage.getItem(stashKey) : null;
      let intendedMeetingId: string | null = null;
      try {
        // The `await` inside the async caller holds the OS-scheduled work
        // in-flight until the Rust command resolves — the WebView
        // environment doesn't expose a native
        // `beginBackgroundTaskWithName`, so this is the strongest
        // in-process hold we have.
        intendedMeetingId = await invoke<string>(command, {
          meeting_title: extra.title ?? 'Meeting',
          platform,
          ...(extra.isT0 ? { existing_meeting_id: existingMeetingId } : {}),
        });
        // T10 stash: remember the minted id so a follow-up T11 t=0 tap
        // in the same WebView session can promote the same row.
        if (!extra.isT0 && stashKey && intendedMeetingId) {
          sessionStorage.setItem(stashKey, intendedMeetingId);
        }
      } catch (err) {
        console.warn(`[IosShell] ${command} failed:`, err);
      }
      handleRecordingToggleRef.current({
        existingMeetingId: intendedMeetingId ?? existingMeetingId ?? undefined,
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
          eventStartMs: string | null;
          isMeetingStart: boolean;
        } | null>('take_pending_ios_notification_tap');
        if (pending && pending.actionId === MEETING_REMINDER_ACTION_RECORD) {
          await handleRecordActionTap({
            title: pending.meetingTitle ?? undefined,
            platform: pending.platform ?? undefined,
            eventStartMs: pending.eventStartMs ?? undefined,
            isT0: pending.isMeetingStart,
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
        const extra = (event.notification?.extra ?? {}) as {
          title?: string;
          platform?: string;
          eventStartMs?: string;
          [k: string]: unknown;
        };
        void handleRecordActionTap({
          title: extra.title,
          platform: extra.platform,
          eventStartMs: extra.eventStartMs,
          isT0: extra[MEETING_REMINDER_EXTRA_T0] === '1',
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
