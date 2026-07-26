'use client';

import { useEffect, useMemo, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { formatDistanceToNow, format, isToday, isTomorrow } from 'date-fns';
import { FileText, Clock, Calendar, Video, ExternalLink } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { calendarService, UpcomingCalendarEvent } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';

function formatEventTime(startIso: string): string {
  const start = new Date(startIso);
  if (isToday(start)) return `Today · ${format(start, 'h:mm a')}`;
  if (isTomorrow(start)) return `Tomorrow · ${format(start, 'h:mm a')}`;
  return format(start, 'EEE, MMM d · h:mm a');
}

function openExternalLink(url: string) {
  invoke('open_external_url', { url }).catch((err) => console.error('Error opening link:', err));
}

const UPCOMING_EVENTS_LIMIT = 3;

/**
 * Blank home state shown while no recording is active. Shows the next 3
 * upcoming meetings merged across whichever calendars (Google, Microsoft)
 * are connected, followed by the 5 most recent meetings, centered, so the
 * page isn't just an empty void between recordings.
 */
export function HomeIdleView() {
  const router = useRouter();
  const { meetings, setCurrentMeeting } = useSidebar();
  const [upcomingEvents, setUpcomingEvents] = useState<UpcomingCalendarEvent[]>([]);

  const recentMeetings = useMemo(() => meetings.slice(0, 5), [meetings]);

  useEffect(() => {
    let cancelled = false;

    (async () => {
      try {
        const [googleStatus, microsoftStatus] = await Promise.all([
          calendarService.getStatus().catch(() => null),
          microsoftCalendarService.getStatus().catch(() => null),
        ]);
        if (cancelled || (!googleStatus && !microsoftStatus)) return;

        const [googleEvents, microsoftEvents] = await Promise.all([
          googleStatus ? calendarService.getUpcomingEvents().catch(() => []) : Promise.resolve([]),
          microsoftStatus ? microsoftCalendarService.getUpcomingEvents().catch(() => []) : Promise.resolve([]),
        ]);
        if (cancelled) return;

        const merged = [...googleEvents, ...microsoftEvents]
          .sort((a, b) => new Date(a.start).getTime() - new Date(b.start).getTime())
          .slice(0, UPCOMING_EVENTS_LIMIT);
        setUpcomingEvents(merged);
      } catch (err) {
        console.error('Error loading upcoming calendar events:', err);
      }
    })();

    return () => {
      cancelled = true;
    };
  }, []);

  const handleOpenMeeting = (id: string, title: string) => {
    setCurrentMeeting({ id, title });
    router.push(`/meeting-details?id=${id}`);
  };

  const hasAnything = upcomingEvents.length > 0 || recentMeetings.length > 0;

  return (
    <div className="flex-1 flex items-center justify-center">
      <div className="w-full max-w-md px-6">
        {upcomingEvents.length > 0 && (
          <div className="mb-6">
            <h2 className="text-sm font-medium text-gray-400 text-center mb-4">Upcoming Meetings</h2>
            <div className="space-y-1">
              {upcomingEvents.map((event, index) => (
                <div key={`${event.start}-${index}`} className="w-full flex flex-col gap-1 px-4 py-3 rounded-lg">
                  <div className="flex items-center justify-between gap-3">
                    <div className="flex items-center gap-3 min-w-0">
                      <div className="flex-shrink-0 flex items-center justify-center w-8 h-8 rounded-full bg-blue-50">
                        <Calendar className="w-4 h-4 text-blue-500" />
                      </div>
                      <span className="truncate text-sm font-medium text-gray-700">
                        {event.summary || 'Untitled event'}
                      </span>
                    </div>
                    <span className="flex-shrink-0 text-xs text-gray-400">{formatEventTime(event.start)}</span>
                  </div>
                  {(event.meeting_link || event.calendar_link) && (
                    <div className="flex items-center gap-4 pl-11">
                      {event.meeting_link && (
                        <button
                          type="button"
                          onClick={() => openExternalLink(event.meeting_link!)}
                          className="flex items-center gap-1 text-xs text-blue-600 hover:text-blue-700 hover:underline"
                        >
                          <Video className="w-3 h-3" />
                          Join
                        </button>
                      )}
                      {event.calendar_link && (
                        <button
                          type="button"
                          onClick={() => openExternalLink(event.calendar_link!)}
                          className="flex items-center gap-1 text-xs text-gray-500 hover:text-gray-700 hover:underline"
                        >
                          <ExternalLink className="w-3 h-3" />
                          View
                        </button>
                      )}
                    </div>
                  )}
                </div>
              ))}
            </div>
          </div>
        )}

        {recentMeetings.length > 0 ? (
          <>
            <h2 className="text-sm font-medium text-gray-400 text-center mb-4">Recent Meetings</h2>
            <div className="space-y-1">
              {recentMeetings.map((meeting) => (
                <button
                  key={meeting.id}
                  onClick={() => handleOpenMeeting(meeting.id, meeting.title)}
                  className="w-full flex items-center justify-between gap-3 px-4 py-3 rounded-lg text-left hover:bg-white hover:shadow-sm transition-colors"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    <div className="flex-shrink-0 flex items-center justify-center w-8 h-8 rounded-full bg-gray-100">
                      <FileText className="w-4 h-4 text-gray-500" />
                    </div>
                    <span className="truncate text-sm font-medium text-gray-700">{meeting.title}</span>
                  </div>
                  {meeting.created_at && (
                    <span className="flex-shrink-0 flex items-center gap-1 text-xs text-gray-400">
                      <Clock className="w-3 h-3" />
                      {formatDistanceToNow(new Date(meeting.created_at), { addSuffix: true })}
                    </span>
                  )}
                </button>
              ))}
            </div>
          </>
        ) : (
          !hasAnything && (
            <p className="text-center text-sm text-gray-400">No meetings yet. Start a recording to get going.</p>
          )
        )}
      </div>
    </div>
  );
}
