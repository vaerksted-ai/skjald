import { useCallback, useRef, useState } from 'react';
import { BlockNoteSummaryViewRef } from '@/components/AISummary/BlockNoteSummaryView';

export interface DraftNotesData {
  markdown?: string;
  summary_json?: any[];
}

/**
 * Local, non-persisted backing state for SummaryPanel during an active recording.
 * There's no saved meeting row yet to write to, so this just holds notes in
 * React state until the recording stops and a real meeting is created.
 */
export function useDraftNotes() {
  const [isEditingTitle, setIsEditingTitle] = useState(false);
  const blockNoteSummaryRef = useRef<BlockNoteSummaryViewRef>(null);

  const onStartEditTitle = useCallback(() => setIsEditingTitle(true), []);
  const onFinishEditTitle = useCallback(() => setIsEditingTitle(false), []);

  const onSaveSummary = useCallback(async (_summary: DraftNotesData) => {}, []);
  const onSummaryChange = useCallback(() => {}, []);
  const onDirtyChange = useCallback(() => {}, []);
  const onRegenerateSummary = useCallback(async () => {}, []);
  const getSummaryStatusMessage = useCallback(() => '', []);

  // Reads the notes editor's current content directly, regardless of dirty
  // state, so nothing typed during the meeting is lost once it's saved.
  const getDraftNotes = useCallback(async (): Promise<DraftNotesData | null> => {
    const markdown = await blockNoteSummaryRef.current?.getMarkdown();
    if (!markdown || !markdown.trim()) return null;
    return { markdown };
  }, []);

  return {
    isEditingTitle,
    onStartEditTitle,
    onFinishEditTitle,
    blockNoteSummaryRef,
    onSaveSummary,
    onSummaryChange,
    onDirtyChange,
    onRegenerateSummary,
    getSummaryStatusMessage,
    getDraftNotes,
  };
}
