import { useCallback, useEffect, useRef } from 'react';
import { useConfig } from '@/contexts/ConfigContext';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { MEETING_REMINDER_ACTION_RECORD, type MeetingReminderActionEvent } from '@/lib/calendarReminders';
import { nextRecordingTarget, parseReminderExtra } from '@/lib/reminderRecordTarget';
import { takePendingReminderAction } from '@/lib/pendingReminderAction';

/**
 * Record on a meeting reminder (iPhone and iPad): starts the recording for the meeting the
 * notification was about - its title, its calendar link and its attendees for the consent screen
 * (see `lib/reminderRecordTarget.ts`).
 *
 * Returns `onReminderAction`, to be called with every notification action; it answers whether it
 * took the action (Record). The start itself waits until the app has read its recording settings
 * (`isRecordingConfigLoaded`), so a Record tapped on a notification that launched the app cold -
 * when the webview comes up after the tap - still starts, with the right devices.
 *
 * On a cold launch the plugin's action event has already fired before any listener exists, so the
 * native side also keeps the last tapped action; `takePendingReminderAction` collects it on mount.
 */
export function useMeetingReminderRecord() {
  const { handleRecordingToggle } = useSidebar();
  const { isRecordingConfigLoaded } = useConfig();
  const { isRecording } = useRecordingState();

  const startRef = useRef(handleRecordingToggle);
  startRef.current = handleRecordingToggle;
  // A Record waiting for the app to be ready to start one.
  const waiting = useRef(false);

  const flush = useCallback(() => {
    if (!waiting.current || !isRecordingConfigLoaded) return;
    waiting.current = false;
    if (isRecording) {
      // Already recording something: leave it running, and do not title a later take after this.
      nextRecordingTarget.set(null);
      return;
    }
    startRef.current();
  }, [isRecordingConfigLoaded, isRecording]);
  useEffect(flush, [flush]);

  const record = useCallback(
    (extra: Record<string, unknown> | undefined) => {
      nextRecordingTarget.set(parseReminderExtra(extra));
      waiting.current = true;
      flush();
    },
    [flush],
  );
  const recordRef = useRef(record);
  recordRef.current = record;

  const onReminderAction = useCallback((event: MeetingReminderActionEvent): boolean => {
    if (event.actionId !== MEETING_REMINDER_ACTION_RECORD) return false;
    // The native copy is authoritative when there is one (it carries the notification's extra
    // data, which the plugin's own event does not); taking it also clears it, so it never starts twice.
    takePendingReminderAction().then((pendingAction) => {
      recordRef.current(pendingAction?.extra ?? event.notification?.extra);
    });
    return true;
  }, []);

  // Cold launch: the tap happened before this listener existed.
  useEffect(() => {
    let live = true;
    takePendingReminderAction().then((pendingAction) => {
      if (live && pendingAction && pendingAction.actionId === MEETING_REMINDER_ACTION_RECORD) {
        recordRef.current(pendingAction.extra);
      }
    });
    return () => {
      live = false;
    };
  }, []);

  return { onReminderAction };
}
