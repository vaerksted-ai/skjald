/**
 * The OS notification permission as the core reports it (`notification_permission_state`).
 * "prompt" means not asked yet, which is not a refusal: only "denied" says reminders are off.
 */
export type NotificationPermission = 'granted' | 'denied' | 'prompt';

/** Where a person turns notifications back on, named for the device they are holding. */
function settingsPath(deviceWord: string): string {
  return deviceWord === 'Mac' || deviceWord === 'computer'
    ? 'System Settings › Notifications › Skjald'
    : 'Settings › Notifications › Skjald';
}

/** The two lines shown while the permission is denied; `null` when there is nothing to say. */
export function remindersOffCopy(
  permission: NotificationPermission | null,
  deviceWord: string,
): { title: string; body: string } | null {
  if (permission !== 'denied') return null;
  return {
    title: 'Reminders are off',
    body: `Skjald cannot notify you while notifications are refused. Turn them on in ${settingsPath(deviceWord)}. Recording still works.`,
  };
}
