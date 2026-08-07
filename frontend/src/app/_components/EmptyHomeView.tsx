'use client';

import { Mic } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';

/**
 * Shown in place of the old dashboard home page when there are no meetings
 * yet - the sidebar's meeting list is the app's home now, so this is just a
 * blank slate with a way to start the first recording.
 */
export function EmptyHomeView() {
  const { handleRecordingToggle } = useSidebar();

  return (
    <div className="relative flex-1 flex items-center justify-center">
      <p className="text-sm text-muted-foreground">No meetings yet. Start a recording to get going.</p>
      <div className="absolute inset-x-0 bottom-12 flex justify-center">
        <button
          type="button"
          onClick={handleRecordingToggle}
          className="flex items-center gap-2 rounded-full bg-foreground px-6 py-3 text-sm font-medium text-background shadow-lg transition-opacity hover:opacity-90"
        >
          <Mic className="w-4 h-4" />
          Start Recording
        </button>
      </div>
    </div>
  );
}
