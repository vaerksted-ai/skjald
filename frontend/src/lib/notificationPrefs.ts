/**
 * Settings > Notifications, as the core stores it (`notifications/settings.rs`).
 *
 * "Meeting reminders" is one choice: Off, or 5, 10 or 15 minutes before. The core keeps it as
 * `show_meeting_reminders` plus a one-element `meeting_reminder_minutes`; an older file that
 * stored several lead times resolves to the shortest offered one, exactly as
 * `reminder_lead_minutes` does in Rust.
 */
import type { NotificationSettings } from '@/contexts/ConfigContext';

export const REMINDER_LEADS = [5, 10, 15] as const;
export type ReminderChoice = 'off' | '5' | '10' | '15';

export const REMINDER_OPTIONS: readonly { value: ReminderChoice; label: string }[] = [
  { value: 'off', label: 'Off' },
  { value: '5', label: '5 min' },
  { value: '10', label: '10 min' },
  { value: '15', label: '15 min' },
];

type Prefs = NotificationSettings['notification_preferences'];

/** The lead time in minutes, or null when reminders are off. Mirrors `reminder_lead_minutes`. */
export function reminderLeadMinutes(prefs: Pick<Prefs, 'show_meeting_reminders' | 'meeting_reminder_minutes'>): number | null {
  if (!prefs.show_meeting_reminders) return null;
  const offered = prefs.meeting_reminder_minutes.filter((m) => (REMINDER_LEADS as readonly number[]).includes(m));
  return offered.length > 0 ? Math.min(...offered) : REMINDER_LEADS[0];
}

export function reminderChoice(prefs: Pick<Prefs, 'show_meeting_reminders' | 'meeting_reminder_minutes'>): ReminderChoice {
  const lead = reminderLeadMinutes(prefs);
  return lead === null ? 'off' : (String(lead) as ReminderChoice);
}

/** The settings with the reminder choice applied. */
export function withReminderChoice(settings: NotificationSettings, choice: ReminderChoice): NotificationSettings {
  const on = choice !== 'off';
  return {
    ...settings,
    notification_preferences: {
      ...settings.notification_preferences,
      show_meeting_reminders: on,
      meeting_reminder_minutes: on ? [Number(choice)] : settings.notification_preferences.meeting_reminder_minutes,
    },
  };
}
