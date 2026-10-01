import { describe, expect, test } from 'bun:test';

import type { NotificationSettings } from '../../src/contexts/ConfigContext';
import { reminderChoice, reminderLeadMinutes, withReminderChoice } from '../../src/lib/notificationPrefs';

const settings = (over: Partial<NotificationSettings['notification_preferences']> = {}): NotificationSettings => ({
  recording_notifications: true,
  time_based_reminders: true,
  meeting_reminders: true,
  respect_do_not_disturb: true,
  notification_sound: true,
  system_permission_granted: true,
  consent_given: true,
  manual_dnd_mode: false,
  notification_preferences: {
    show_recording_paused: true,
    show_recording_resumed: true,
    show_transcription_complete: true,
    show_meeting_reminders: true,
    show_system_errors: true,
    meeting_reminder_minutes: [5],
    ...over,
  },
});

describe('meeting reminder choice', () => {
  test('reads Off / 5 / 10 / 15', () => {
    expect(reminderChoice(settings({ show_meeting_reminders: false }).notification_preferences)).toBe('off');
    expect(reminderChoice(settings({ meeting_reminder_minutes: [10] }).notification_preferences)).toBe('10');
    expect(reminderChoice(settings({ meeting_reminder_minutes: [15] }).notification_preferences)).toBe('15');
  });

  test('an older file with several lead times resolves to the shortest offered one (as the core does)', () => {
    expect(reminderLeadMinutes(settings({ meeting_reminder_minutes: [15, 5] }).notification_preferences)).toBe(5);
    expect(reminderLeadMinutes(settings({ meeting_reminder_minutes: [] }).notification_preferences)).toBe(5);
  });

  test('choosing a lead turns reminders on with exactly that lead; Off keeps the last lead', () => {
    const on = withReminderChoice(settings({ show_meeting_reminders: false }), '15');
    expect(on.notification_preferences.show_meeting_reminders).toBe(true);
    expect(on.notification_preferences.meeting_reminder_minutes).toEqual([15]);
    const off = withReminderChoice(on, 'off');
    expect(off.notification_preferences.show_meeting_reminders).toBe(false);
    expect(off.notification_preferences.meeting_reminder_minutes).toEqual([15]);
  });
});
