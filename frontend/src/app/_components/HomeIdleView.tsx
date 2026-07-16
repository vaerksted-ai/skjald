'use client';

import { useMemo } from 'react';
import { useRouter } from 'next/navigation';
import { formatDistanceToNow } from 'date-fns';
import { FileText, Clock } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';

/**
 * Blank home state shown while no recording is active. Lists the 5 most
 * recent meetings, centered, so the page isn't just an empty void between
 * recordings.
 */
export function HomeIdleView() {
  const router = useRouter();
  const { meetings, setCurrentMeeting } = useSidebar();

  const recentMeetings = useMemo(() => meetings.slice(0, 5), [meetings]);

  const handleOpenMeeting = (id: string, title: string) => {
    setCurrentMeeting({ id, title });
    router.push(`/meeting-details?id=${id}`);
  };

  return (
    <div className="flex-1 flex items-center justify-center">
      <div className="w-full max-w-md px-6">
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
          <p className="text-center text-sm text-gray-400">No meetings yet. Start a recording to get going.</p>
        )}
      </div>
    </div>
  );
}
