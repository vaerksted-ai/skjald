"use client";

import { useCallback, useEffect, useMemo, useRef, useState, forwardRef, useImperativeHandle } from 'react';
import dynamic from 'next/dynamic';
import type { Block } from '@blocknote/core';
import { Transcript } from '@/types';
import { useDebouncedCallback } from '@/hooks/useDebouncedCallback';
import "@blocknote/shadcn/style.css";

// Dynamically import BlockNote Editor to avoid SSR issues
const Editor = dynamic(() => import('../BlockNoteEditor/Editor'), { ssr: false });

const AUTOSAVE_WAIT_MS = 1500;
const AUTOSAVE_MAX_WAIT_MS = 8000;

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

// The exact leading text rendered as non-editable bold prefix -- kept in sync with
// segmentsToBlocks so handleSave can strip precisely this, even though BlockNote joins
// all text spans (regardless of style) into one plain string on read-back.
function segmentPrefix(t: Transcript): string {
  return `${t.speaker_name ? `${t.speaker_name}: ` : ''}${formatTimestamp(t.audio_start_time, t.timestamp)} `;
}

function segmentsToBlocks(transcripts: Transcript[]): any[] {
  return transcripts.map(t => ({
    id: t.id,
    type: 'paragraph',
    content: [
      ...(t.speaker_name ? [{ type: 'text', text: `${t.speaker_name}: `, styles: { bold: true } }] : []),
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
  const originalPrefixById = useRef<Map<string, string>>(new Map());
  const isContentLoaded = useRef(false);
  const isDirtyRef = useRef(false);

  const initialContent = useMemo(() => segmentsToBlocks(transcripts), [transcripts]);

  useEffect(() => {
    isDirtyRef.current = isDirty;
  }, [isDirty]);

  useEffect(() => {
    // `transcripts` can change for reasons unrelated to this editor's own saves
    // (e.g. a speaker rename applied elsewhere). Rebasing onto it while the user
    // has unsaved local edits would silently clear isDirty and drop the pending
    // debounced save, so skip until those edits are saved.
    if (isDirtyRef.current) {
      return;
    }

    originalTextById.current = new Map(transcripts.map(t => [t.id, t.text]));
    originalPrefixById.current = new Map(transcripts.map(t => [t.id, segmentPrefix(t)]));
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
      debouncedSave();
    }
  }, []);

  useEffect(() => {
    onDirtyChange?.(isDirty);
  }, [isDirty, onDirtyChange]);

  const handleSave = useCallback(async () => {
    if (!isDirty) return;

    const updates = currentBlocks
      .filter(b => originalTextById.current.has(b.id))
      .map(b => {
        const prefix = originalPrefixById.current.get(b.id) ?? '';
        const rawText = blockPlainText(b);
        const text = prefix && rawText.startsWith(prefix)
          ? rawText.slice(prefix.length)
          : rawText.replace(TIMESTAMP_PREFIX_RE, '');
        return { id: b.id, text };
      })
      .filter(u => u.text !== originalTextById.current.get(u.id));

    if (updates.length === 0) {
      setIsDirty(false);
      return;
    }

    try {
      await onSaveSegments(updates);
      updates.forEach(u => originalTextById.current.set(u.id, u.text));
      setIsDirty(false);
    } catch {
      // Keep isDirty true so the debounced save retries on the next edit/flush.
    }
  }, [isDirty, currentBlocks, onSaveSegments]);

  const debouncedSave = useDebouncedCallback(handleSave, {
    wait: AUTOSAVE_WAIT_MS,
    maxWait: AUTOSAVE_MAX_WAIT_MS,
  });

  useImperativeHandle(ref, () => ({
    saveEdits: handleSave,
    isDirty,
  }), [handleSave, isDirty]);

  return (
    <div className="transcript-editor flex flex-col w-full min-h-full">
      <div className="w-full px-9 py-4">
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
