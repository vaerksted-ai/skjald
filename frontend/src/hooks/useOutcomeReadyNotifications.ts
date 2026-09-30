import { useEffect, useRef } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { deviceKindNow } from '@/hooks/usePlatform';
import { outcomeReadyRoute } from '@/lib/outcomeReadyNotifications';
import { registerMeetingReminderActionType, subscribeMeetingReminderActions } from '@/lib/calendarReminders';

/**
 * The "<title> is ready" notification on the iPad, which has no IosShell: registers its
 * action buttons, sends a tap to the session (Open, Send... or Read transcript), and
 * tells the core whether the app is in front so it only notifies when it is not. On the
 * Mac the core reads window focus itself and notifications carry no action buttons.
 */
export function useOutcomeReadyNotifications() {
  const router = useRouter();
  const routerRef = useRef(router);
  routerRef.current = router;

  useEffect(() => {
    if (deviceKindNow() !== 'ipad') return;
    let unsubscribe: (() => void) | undefined;
    let unmounted = false;

    registerMeetingReminderActionType().catch((error) => {
      console.warn('[Notifications] Failed to register action types:', error);
    });
    subscribeMeetingReminderActions((event) => {
      const route = outcomeReadyRoute(event);
      if (route) routerRef.current.push(route);
    }).then((unsub) => {
      if (unmounted) unsub();
      else unsubscribe = unsub;
    });

    const reportForeground = () =>
      invoke('set_app_foreground', { foreground: document.visibilityState === 'visible' }).catch(() => {});
    reportForeground();
    document.addEventListener('visibilitychange', reportForeground);

    return () => {
      unmounted = true;
      unsubscribe?.();
      document.removeEventListener('visibilitychange', reportForeground);
    };
  }, []);
}
