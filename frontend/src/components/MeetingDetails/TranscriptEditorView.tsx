"use client";

import { useCallback, useEffect, useMemo, useRef, useState, forwardRef, useImperativeHandle } from 'react';
import dynamic from 'next/dynamic';
import type { Block } from '@blocknote/core';
import { Transcript } from '@/types';
import "@blocknote/shadcn/style.css";

// Dynamically import BlockNote Editor to avoid SSR issues
const Editor = dynamic(() => import('../BlockNoteEditor/Editor'), { ssr: false });

interface TranscriptEditorViewProps {
  transcripts: Transcript[];
  onSaveSegments: (updates: { id: string; text: string }[]) => Promise<void>;
  onDirtyChange?: (isDirty: boolean) => void;
}

export interface TranscriptEditorViewRef {
  saveEdits: () => Promise<void>;
  isDirty: boolean;
}

const TIMESTAMP_PREFIX_RE = /^\[\d{2}:\d{2}\]\s*/;

function formatTimestamp(seconds: number | undefined, fallbackTimestamp: string): string {
  if (seconds === undefined) {
    return fallbackTimestamp;
  }
  const totalSecs = Math.floor(seconds);
  const mins = Math.floor(totalSecs / 60);
  const secs = totalSecs % 60;
  return `[${mins.toString().padStart(2, '0')}:${secs.toString().padStart(2, '0')}]`;
}

function segmentsToBlocks(transcripts: Transcript[]): any[] {
  return transcripts.map(t => ({
    id: t.id,
    type: 'paragraph',
    content: [
      { type: 'text', text: `${formatTimestamp(t.audio_start_time, t.timestamp)} `, styles: { bold: true } },
      { type: 'text', text: t.text, styles: {} },
    ],
  }));
}

function blockPlainText(block: Block): string {
  if (!Array.isArray(block.content)) {
    return '';
  }
  return (block.content as any[])
    .filter(c => c?.type === 'text')
    .map(c => c.text as string)
    .join('');
}

// Renders one editable paragraph block per transcript segment in the same BlockNote
// editor used for AI summary notes. Only text edits to existing segments persist --
// structural changes (added/removed/reordered blocks) are intentionally not synced back.
export const TranscriptEditorView = forwardRef<TranscriptEditorViewRef, TranscriptEditorViewProps>(({
  transcripts,
  onSaveSegments,
  onDirtyChange,
}, ref) => {
  const [isDirty, setIsDirty] = useState(false);
  const [currentBlocks, setCurrentBlocks] = useState<Block[]>([]);
  const originalTextById = useRef<Map<string, string>>(new Map());
  const isContentLoaded = useRef(false);

  const initialContent = useMemo(() => segmentsToBlocks(transcripts), [transcripts]);

  useEffect(() => {
    originalTextById.current = new Map(transcripts.map(t => [t.id, t.text]));
    isContentLoaded.current = false;
    setIsDirty(false);

    // Delay to ensure editor has finished rendering before allowing onChange to mark dirty
    const timeout = setTimeout(() => {
      isContentLoaded.current = true;
    }, 100);
    return () => clearTimeout(timeout);
  }, [transcripts]);

  const handleEditorChange = useCallback((blocks: Block[]) => {
    if (isContentLoaded.current) {
      setCurrentBlocks(blocks);
      setIsDirty(true);
    }
  }, []);

  useEffect(() => {
    onDirtyChange?.(isDirty);
  }, [isDirty, onDirtyChange]);

  const handleSave = useCallback(async () => {
    if (!isDirty) return;

    const updates = currentBlocks
      .filter(b => originalTextById.current.has(b.id))
      .map(b => ({ id: b.id, text: blockPlainText(b).replace(TIMESTAMP_PREFIX_RE, '') }))
      .filter(u => u.text !== originalTextById.current.get(u.id));

    if (updates.length > 0) {
      await onSaveSegments(updates);
      updates.forEach(u => originalTextById.current.set(u.id, u.text));
    }

    setIsDirty(false);
  }, [isDirty, currentBlocks, onSaveSegments]);

  useImperativeHandle(ref, () => ({
    saveEdits: handleSave,
    isDirty,
  }), [handleSave, isDirty]);

  return (
    <div className="flex flex-col w-full">
      <div className="w-full">
        <Editor
          initialContent={initialContent as Block[]}
          onChange={handleEditorChange}
          editable={true}
        />
      </div>
    </div>
  );
});

TranscriptEditorView.displayName = 'TranscriptEditorView';
