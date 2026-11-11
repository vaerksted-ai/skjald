'use client';

import { CalendarSettings } from '@/components/CalendarSettings';
import { NotificationCards } from './GeneralPage';

/** Settings > Calendar & reminders: the calendars Skjald reads, then the reminder before a meeting (it needs a calendar). */
export function CalendarAndRemindersPage() {
  return (
    <>
      <CalendarSettings />
      <div className="mb-2 mt-6 font-mono text-eyebrow uppercase text-dim">Reminders</div>
      <NotificationCards />
    </>
  );
}
