'use client';

import React, { useEffect, useState } from 'react';
import { format } from 'date-fns';
import { toast } from 'sonner';
import { type CalendarLinkSuggestion, sessionService } from '@/services/sessionService';
import { IosSheet } from '../ios/IosSheet';

/**
 * "Link to a calendar event": the events near when this was recorded, to pick one by hand (the automatic
 * "Was this …?" only speaks when exactly one fits). Linking brings the invite, so the people can be named
 * and the number of voices defaults to the invite's.
 */
export function CalendarLinkDialog({
  open,
  meetingId,
  onClose,
  onLinked,
}: {
  open: boolean;
  meetingId: string;
  onClose: () => void;
  onLinked: () => void;
}) {
  const [events, setEvents] = useState<CalendarLinkSuggestion[] | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setEvents(null);
    sessionService
      .calendarEventsAround(meetingId)
      .then((e) => !cancelled && setEvents(e))
      .catch(() => !cancelled && setEvents([]));
    return () => {
      cancelled = true;
    };
  }, [open, meetingId]);

  const link = async (event: CalendarLinkSuggestion) => {
    if (busy) return;
    setBusy(true);
    try {
      await sessionService.linkCalendarEvent(meetingId, event);
      onClose();
      onLinked();
      toast.success(`Linked to ${event.title}`);
    } catch (e) {
      toast.error('Could not link the meeting', { description: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <IosSheet open={open} onClose={onClose} label="Link to a calendar event" width={440}>
      <h2 className="text-[1.3125rem] font-bold leading-[1.2] tracking-[-0.025em] text-fg">Link to a calendar event</h2>
      <p className="mt-2 text-[0.8438rem] leading-[1.5] text-lede">
        Linking brings the invite along, so the people on it can be named and the voices are counted from it.
      </p>
      <div className="mt-4 flex max-h-[50vh] flex-col gap-1.5 overflow-y-auto">
        {events === null && <p className="text-[0.8125rem] text-lede">Looking at your calendars…</p>}
        {events?.length === 0 && (
          <p className="text-[0.8125rem] text-lede">
            No events found around this recording. Connect a calendar in Settings › Calendar, or check that Skjald may read it.
          </p>
        )}
        {events?.map((e) => (
          <button
            key={`${e.source}-${e.id}`}
            type="button"
            disabled={busy}
            onClick={() => void link(e)}
            className="glass press flex min-h-11 flex-col items-start rounded-[14px] px-4 py-2.5 text-left disabled:opacity-50"
          >
            <span className="text-[0.9062rem] font-semibold text-fg">{e.title || 'Untitled event'}</span>
            <span className="text-[0.8125rem] text-lede">
              {format(new Date(e.start), 'EEE d MMM, HH:mm')}–{format(new Date(e.end), 'HH:mm')}
              {e.attendees.length > 0 ? ` · ${e.attendees.length + 1} people` : ''}
            </span>
          </button>
        ))}
      </div>
      <div className="mt-[18px] flex justify-end">
        <button
          type="button"
          onClick={onClose}
          className="press min-h-11 rounded-full border-[0.5px] border-fg/20 px-[18px] py-[11px] text-[0.875rem] font-semibold text-ink"
        >
          Cancel
        </button>
      </div>
    </IosSheet>
  );
}
