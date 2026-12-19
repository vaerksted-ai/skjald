'use client';

import React, { useCallback, useEffect, useRef, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { deviceWordNow, useIsIOSPhone } from '@/hooks/usePlatform';
import { usePermissionCheck } from '@/hooks/usePermissionCheck';
import { EMPTY_STATES } from '@/lib/firstRun';
import { calendarService } from '@/services/calendarService';
import { appleCalendarConnected, appleCalendarService } from '@/services/appleCalendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';

const DISMISS_KEY = 'skjald.home.calendarOffDismissed';
const CARD = 'glass animate-fade !rounded-[18px] px-[18px] py-4';
const PRIMARY =
  'press min-h-11 py-2 rounded-full bg-sunset-deep px-5 text-[0.875rem] font-semibold text-on-sunset focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';
const SECONDARY =
  'press min-h-11 py-2 rounded-full border-[0.5px] border-rule px-5 text-[0.875rem] font-semibold text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

/**
 * v5.1 empty states that sit at the top of Home. Calendar off: no calendar is connected, so
 * Today has nothing to show, and the card offers one step (Settings, where Google and Outlook
 * connect) or "Not now", which is remembered on this device. Microphone off (iPhone only; the
 * desk has the sidebar's permission card): Skjald has no input to hear, and the card says
 * where to turn it on, or to import a recording instead.
 */
export function HomeEmptyCards() {
  return (
    <>
      <MicrophoneOffCard />
      <CalendarOffCard />
    </>
  );
}

function CalendarOffCard() {
  const router = useRouter();
  // null until both services have answered: nothing flashes while the answer is unknown.
  const [connected, setConnected] = useState<boolean | null>(null);
  const [dismissed, setDismissed] = useState(true);

  useEffect(() => {
    try {
      setDismissed(localStorage.getItem(DISMISS_KEY) === '1');
    } catch {
      setDismissed(false);
    }
    Promise.all([
      calendarService.getStatus().catch(() => undefined),
      microsoftCalendarService.getStatus().catch(() => undefined),
      appleCalendarService.status(),
    ]).then(([google, microsoft, apple]) => {
      // A failed read is not "off": only a clean "not connected" from all of them shows the card.
      setConnected(
        google === undefined || microsoft === undefined ? true : Boolean(google || microsoft || appleCalendarConnected(apple)),
      );
    });
  }, []);

  if (connected !== false || dismissed) return null;
  const copy = EMPTY_STATES.calendar;
  return (
    <div className={`${CARD} mt-4`}>
      <div className="font-mono text-eyebrow uppercase text-dim">Today</div>
      <h2 className="mt-1.5 text-[1.25rem] font-bold tracking-[-0.02em] text-fg">{copy.title}</h2>
      <p className="mt-1.5 font-serif text-[1rem] leading-[1.5] text-ink-muted [text-wrap:pretty]">
        {copy.body(deviceWordNow())}
      </p>
      <div className="mt-3.5 flex gap-2.5">
        <button type="button" onClick={() => router.push('/settings/calendar')} className={PRIMARY}>
          {copy.action}
        </button>
        <button
          type="button"
          onClick={() => {
            setDismissed(true);
            try {
              localStorage.setItem(DISMISS_KEY, '1');
            } catch {
              // Not remembered; it shows again next time.
            }
          }}
          className={SECONDARY}
        >
          {copy.dismiss}
        </button>
      </div>
    </div>
  );
}

function MicrophoneOffCard() {
  const router = useRouter();
  const phone = useIsIOSPhone();
  const { hasMicrophone, isChecking, checkPermissions } = usePermissionCheck();
  // Coming back from Settings: look again.
  const recheck = useRef(checkPermissions);
  recheck.current = checkPermissions;
  useEffect(() => {
    const onFocus = () => void recheck.current();
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, []);
  // Hide only until the first answer; a recheck keeps the last one.
  const answered = useRef(false);
  if (!isChecking) answered.current = true;

  const openSettings = useCallback(() => {
    invoke('open_external_url', { url: 'app-settings:' }).catch((error) =>
      console.error('Could not open Settings:', error),
    );
  }, []);

  if (!phone || !answered.current || hasMicrophone) return null;
  const copy = EMPTY_STATES.microphone;
  return (
    <div role="status" className={`${CARD} mt-4`}>
      <h2 className="text-[1.25rem] font-bold tracking-[-0.02em] text-fg">{copy.title}</h2>
      <p className="mt-1.5 font-serif text-[1rem] leading-[1.5] text-ink-muted [text-wrap:pretty]">{copy.body}</p>
      <div className="mt-3.5 flex flex-wrap gap-2.5">
        <button type="button" onClick={openSettings} className={PRIMARY}>
          {copy.action}
        </button>
        <button type="button" onClick={() => router.push('/import')} className={SECONDARY}>
          {copy.alternative}
        </button>
      </div>
    </div>
  );
}
