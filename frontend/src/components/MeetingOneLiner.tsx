'use client';

import { FileText } from 'lucide-react';
import { format, isToday, isYesterday } from 'date-fns';

export function formatMeetingOneLinerDate(date: Date): string {
  if (isToday(date)) return 'Today';
  if (isYesterday(date)) return 'Yesterday';
  if (date.getFullYear() === new Date().getFullYear()) return format(date, 'MMM d');
  return format(date, 'MMM d, yyyy');
}

interface MeetingOneLinerProps {
  title: string;
  dateLabel: string;
  onClick: () => void;
}

export function MeetingOneLiner({ title, dateLabel, onClick }: MeetingOneLinerProps) {
  return (
    <button
      onClick={onClick}
      className="w-full flex items-center justify-between gap-4 py-3.5 text-left rounded-md hover:bg-muted transition-colors"
    >
      <div className="flex items-center gap-3 min-w-0">
        <FileText className="w-4 h-4 text-muted-foreground flex-shrink-0" strokeWidth={1.75} />
        <span className="truncate text-sm font-medium text-foreground">{title}</span>
      </div>
      <span className="flex-shrink-0 text-xs text-muted-foreground tracking-wide [font-variant-caps:all-small-caps]">
        {dateLabel}
      </span>
    </button>
  );
}
