'use client';

import React, { useMemo } from 'react';
import { useRouter } from 'next/navigation';
import { format } from 'date-fns';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import type { CurrentMeeting } from '@/components/Sidebar/SidebarProvider';
import { formatMeetingOneLinerDate } from '@/components/MeetingOneLiner';
import { SessionStateBadge } from '@/components/session/SessionStateBadge';

// Same window the sidebar uses to flag a just-finished recording.
const NEW_BADGE_WINDOW_MS = 5 * 60 * 1000;

interface SessionRow {
  meeting: CurrentMeeting;
  dayHeader: string | null;
  meta: string;
  isNew: boolean;
}

/**
 * The iPhone home screen: every meeting, newest first, grouped under day headers.
 * Replaces HomeIdleView on iOS, where there is no sidebar to browse meetings from.
 */
export function IosSessionsList() {
  const router = useRouter();
  const { meetings, setCurrentMeeting } = useSidebar();

  const rows = useMemo<SessionRow[]>(() => {
    let lastDay: string | null = null;

    return meetings.map((meeting) => {
      const created = meeting.created_at ? new Date(meeting.created_at) : null;
      const day = created ? formatMeetingOneLinerDate(created) : null;
      const dayHeader = day && day !== lastDay ? day : null;
      if (day) lastDay = day;

      return {
        meeting,
        dayHeader,
        meta: created ? format(created, 'HH:mm') : '',
        isNew: !!created && Date.now() - created.getTime() < NEW_BADGE_WINDOW_MS,
      };
    });
  }, [meetings]);

  const openMeeting = (meeting: CurrentMeeting) => {
    setCurrentMeeting({ id: meeting.id, title: meeting.title });
    router.push(`/meeting-details?id=${meeting.id}`);
  };

  if (rows.length === 0) {
    return (
      <div className="flex h-full items-center justify-center px-8">
        <p className="text-center text-sm text-muted-foreground">
          No sessions yet. Tap Record to capture one.
        </p>
      </div>
    );
  }

  return (
    <div className="flex-1">
      {rows.map(({ meeting, dayHeader, meta, isNew }, i) => (
        <React.Fragment key={meeting.id}>
          {dayHeader && (
            <div className="mono-label px-5 pb-2 pt-5 text-muted-foreground">{dayHeader}</div>
          )}
          <button
            type="button"
            onClick={() => openMeeting(meeting)}
            className={`block w-full border-t border-border px-5 py-[17px] text-left transition-colors active:bg-muted ${
              i === rows.length - 1 ? 'border-b' : ''
            }`}
          >
            <div className="flex items-center gap-[9px]">
              <span className="min-w-0 flex-1 truncate text-[16.5px] font-semibold tracking-[-0.01em] text-foreground">
                {meeting.title}
              </span>
              {isNew && (
                <span className="mono-label !text-[9.5px] shrink-0 rounded-[5px] bg-accent/[0.12] px-[7px] py-[3px] text-accent">
                  New
                </span>
              )}
            </div>
            {meeting.state ? (
              <SessionStateBadge
                state={meeting.state}
                failureReason={meeting.failure_reason ?? null}
                finalizingStage={meeting.finalizing_stage ?? null}
                duration={meta || null}
              />
            ) : (
              meta && <div className="mono-label mt-[5px] text-muted-foreground">{meta}</div>
            )}
          </button>
        </React.Fragment>
      ))}
    </div>
  );
}
