"use client";

import { Summary } from '@/types';
import { EditableTitle } from '@/components/EditableTitle';
import { BlockNoteSummaryView, BlockNoteSummaryViewRef } from '@/components/AISummary/BlockNoteSummaryView';
import Analytics from '@/lib/analytics';
import { RefObject } from 'react';

interface SummaryPanelProps {
  meeting: {
    id: string;
    title: string;
    created_at: string;
  };
  meetingTitle: string;
  onTitleChange: (title: string) => void;
  isEditingTitle: boolean;
  onStartEditTitle: () => void;
  onFinishEditTitle: () => void;
  summaryRef: RefObject<BlockNoteSummaryViewRef>;
  aiSummary: Summary | null;
  summaryStatus: 'idle' | 'processing' | 'summarizing' | 'regenerating' | 'completed' | 'error';
  onSaveSummary: (summary: Summary | { markdown?: string; summary_json?: any[] }) => Promise<void>;
  onSummaryChange: (summary: Summary) => void;
  onDirtyChange: (isDirty: boolean) => void;
  summaryError: string | null;
  onRegenerateSummary: () => Promise<void>;
  getSummaryStatusMessage: (status: 'idle' | 'processing' | 'summarizing' | 'regenerating' | 'completed' | 'error') => string;
}

export function SummaryPanel({
  meeting,
  meetingTitle,
  onTitleChange,
  isEditingTitle,
  onStartEditTitle,
  onFinishEditTitle,
  summaryRef,
  aiSummary,
  summaryStatus,
  onSaveSummary,
  onSummaryChange,
  onDirtyChange,
  summaryError,
  onRegenerateSummary,
  getSummaryStatusMessage,
}: SummaryPanelProps) {
  return (
    <div className="flex-1 min-w-0 flex flex-col bg-white overflow-hidden">
      <div className="relative pl-[74px] pr-24 pt-6 pb-4 shrink-0">
        <EditableTitle
          title={meetingTitle}
          isEditing={isEditingTitle}
          onStartEditing={onStartEditTitle}
          onFinishEditing={onFinishEditTitle}
          onChange={onTitleChange}
        />
        <div className="pointer-events-none absolute left-0 right-0 top-full h-8 z-10 bg-gradient-to-b from-white to-transparent" />
      </div>
      <div className="flex-1 overflow-y-auto min-h-0">
        <div className="p-6 w-full">
          <BlockNoteSummaryView
            key={aiSummary ? 'summary' : 'draft'}
            ref={summaryRef}
            summaryData={aiSummary}
            onSave={onSaveSummary}
            onSummaryChange={onSummaryChange}
            onDirtyChange={onDirtyChange}
            status={summaryStatus}
            error={summaryError}
            onRegenerateSummary={() => {
              Analytics.trackButtonClick('regenerate_summary', 'meeting_details');
              onRegenerateSummary();
            }}
            meeting={{
              id: meeting.id,
              title: meetingTitle,
              created_at: meeting.created_at
            }}
          />
        </div>
        {summaryStatus !== 'idle' && (
          <div className={`mt-4 p-4 rounded-lg ${summaryStatus === 'error' ? 'bg-red-100 text-red-700' :
            summaryStatus === 'completed' ? 'bg-green-100 text-green-700' :
              'bg-blue-100 text-blue-700'
            }`}>
            <p className="text-sm font-medium">{getSummaryStatusMessage(summaryStatus)}</p>
          </div>
        )}
      </div>
    </div>
  );
}
