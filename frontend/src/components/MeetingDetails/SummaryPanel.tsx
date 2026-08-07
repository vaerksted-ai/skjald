"use client";

import { Summary } from '@/types';
import { EditableTitle } from '@/components/EditableTitle';
import { BlockNoteSummaryView, BlockNoteSummaryViewRef } from '@/components/AISummary/BlockNoteSummaryView';
import Analytics from '@/lib/analytics';
import { useIsIOSPhone } from '@/hooks/usePlatform';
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
  onSavingChange?: (isSaving: boolean) => void;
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
  onSavingChange,
  summaryError,
  onRegenerateSummary,
  getSummaryStatusMessage,
}: SummaryPanelProps) {
  // The iPhone top nav (IosTopNav) already shows the meeting title in its header,
  // so this in-body title would be a duplicate there. Desktop/iPad have no such
  // header and keep it as the only (editable) title.
  const isIOSPhone = useIsIOSPhone();

  return (
    <div className="flex-1 min-w-0 flex flex-col bg-background overflow-hidden">
      {!isIOSPhone && (
        <div className="relative px-9 pt-8 pb-5 shrink-0">
          <EditableTitle
            title={meetingTitle}
            isEditing={isEditingTitle}
            onStartEditing={onStartEditTitle}
            onFinishEditing={onFinishEditTitle}
            onChange={onTitleChange}
            sizeClassName="text-[26px] font-bold leading-[1.1] tracking-tight"
          />
          <div className="pointer-events-none absolute left-0 right-0 bottom-0 h-5 z-10 bg-gradient-to-b from-background to-transparent" />
        </div>
      )}
      <div className="flex-1 overflow-y-auto min-h-0">
        <div className={`summary-reading min-h-full flex flex-col px-9 pb-16 w-full ${isIOSPhone ? 'pt-6' : ''}`}>
          <BlockNoteSummaryView
            key={aiSummary ? 'summary' : 'draft'}
            ref={summaryRef}
            summaryData={aiSummary}
            onSave={onSaveSummary}
            onSummaryChange={onSummaryChange}
            onDirtyChange={onDirtyChange}
            onSavingChange={onSavingChange}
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
          <div className={`mx-9 mt-4 mb-8 rounded-lg p-4 ${summaryStatus === 'error' ? 'bg-destructive/10 text-destructive' :
            summaryStatus === 'completed' ? 'bg-success/10 text-success' :
              'bg-accent/10 text-accent'
            }`}>
            <p className="text-sm font-medium">{getSummaryStatusMessage(summaryStatus)}</p>
          </div>
        )}
      </div>
    </div>
  );
}
