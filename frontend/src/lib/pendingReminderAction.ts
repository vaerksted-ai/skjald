import { invoke } from '@tauri-apps/api/core';

/**
 * The notification action the person last tapped, as the native side kept it.
 *
 * `tauri-plugin-notification` delivers a tapped action to the webview only if a listener is
 * registered at that moment - a tap that launches the app cold arrives before the webview exists,
 * and the plugin's event does not carry the notification's `extra` data either. The vendored
 * plugin therefore also stores the last tapped action (`UserDefaults`, written in
 * `NotificationHandler.didReceive`), and `eventkit_take_pending_reminder_action` hands it over once.
 */
export interface PendingReminderAction {
  actionId: string;
  /** The notification's extra data (`reminderRecordTarget.ts`). */
  extra: Record<string, string>;
}

/** Actions older than this are ignored: a stale tap must not start a recording later. */
export const PENDING_ACTION_MAX_AGE_MS = 5 * 60_000;

/** Pure: the stored action if it is fresh and well formed. */
export function freshPendingAction(raw: unknown, now: number = Date.now()): PendingReminderAction | null {
  if (!raw || typeof raw !== 'object') return null;
  const value = raw as { actionId?: unknown; extra?: unknown; at?: unknown };
  if (typeof value.actionId !== 'string' || !value.actionId) return null;
  if (typeof value.at !== 'number' || now - value.at * 1000 > PENDING_ACTION_MAX_AGE_MS || value.at * 1000 > now + 60_000) {
    return null;
  }
  const extra: Record<string, string> = {};
  if (value.extra && typeof value.extra === 'object') {
    for (const [key, v] of Object.entries(value.extra as Record<string, unknown>)) {
      if (typeof v === 'string') extra[key] = v;
    }
  }
  return { actionId: value.actionId, extra };
}

/** Consumes the stored action (null off iOS, or when there is none). */
export async function takePendingReminderAction(): Promise<PendingReminderAction | null> {
  try {
    return freshPendingAction(await invoke('eventkit_take_pending_reminder_action'));
  } catch {
    return null;
  }
}
