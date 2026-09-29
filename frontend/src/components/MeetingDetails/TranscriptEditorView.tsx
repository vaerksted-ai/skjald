"use client";

import { useCallback, useEffect, useMemo, useRef, useState, forwardRef, useImperativeHandle } from 'react';
import dynamic from 'next/dynamic';
import type { Block } from '@blocknote/core';
import { Transcript } from '@/types';
import { useDebouncedCallback } from '@/hooks/useDebouncedCallback';
import { useSaveOnUnmount } from '@/hooks/useSaveOnUnmount';
import "@blocknote/shadcn/style.css";

// Dynamically import BlockNote Editor to avoid SSR issues
const Editor = dynamic(() => import('../BlockNoteEditor/Editor'), { ssr: false });

const AUTOSAVE_WAIT_MS = 1500;
const AUTOSAVE_MAX_WAIT_MS = 8000;

interface TranscriptEditorViewProps {
  transcripts: Transcript[];
  onSaveSegments: (updates: { id: string; text: string }[]) => Promise<void>;
  onReassignSpeaker: (transcriptId: string, speakerName: string) => Promise<void>;
  onDirtyChange?: (isDirty: boolean) => void;
}

export interface TranscriptEditorViewRef {
  saveEdits: () => Promise<void>;
  isDirty: boolean;
}

// Matches the `[MM:SS]` timestamp anywhere in a run of text, not just at the start --
// used to split an edited bold prefix into its (possibly-edited) name part and its
// timestamp part.
const TIMESTAMP_RE = /\[\d{2}:\d{2}\]\s*/;

function formatTimestamp(seconds: number | undefined, fallbackTimestamp: string): string {
  if (seconds === undefined) {
    return fallbackTimestamp;
  }
  const totalSecs = Math.floor(seconds);
  const mins = Math.floor(totalSecs / 60);
  const secs = totalSecs % 60;
  return `[${mins.toString().padStart(2, '0')}:${secs.toString().padStart(2, '0')}]`;
}

function buildBlockContent(t: Transcript, bodyText: string): any[] {
  return [
    ...(t.speaker_name ? [{ type: 'text', text: `${t.speaker_name}: `, styles: { bold: true } }] : []),
    { type: 'text', text: `${formatTimestamp(t.audio_start_time, t.timestamp)} `, styles: { bold: true } },
    { type: 'text', text: bodyText, styles: {} },
  ];
}

function segmentsToBlocks(transcripts: Transcript[]): any[] {
  return transcripts.map(t => ({
    id: t.id,
    type: 'paragraph',
    content: buildBlockContent(t, t.text),
  }));
}

// Splits a block's content into its leading bold spans (the non-editable-by-design
// "SpeakerName: [MM:SS] " prefix) and everything after (the actual transcript body),
// by style rather than by string-matching a remembered prefix -- so it stays correct
// even after the prefix itself has been edited (see handleSave).
function splitBlockContent(block: Block): { boldText: string; bodyText: string } {
  const spans = Array.isArray(block.content) ? (block.content as any[]) : [];
  let i = 0;
  while (i < spans.length && spans[i]?.type === 'text' && spans[i]?.styles?.bold) {
    i++;
  }
  const joinText = (arr: any[]) => arr.filter(c => c?.type === 'text').map(c => c.text as string).join('');
  return {
    boldText: joinText(spans.slice(0, i)),
    bodyText: joinText(spans.slice(i)),
  };
}

// Renders one editable paragraph block per transcript segment in the same BlockNote
// editor used for AI summary notes. Only text edits to existing segments persist --
// structural changes (added/removed/reordered blocks) are intentionally not synced back.
export const TranscriptEditorView = forwardRef<TranscriptEditorViewRef, TranscriptEditorViewProps>(({
  transcripts,
  onSaveSegments,
  onReassignSpeaker,
  onDirtyChange,
}, ref) => {
  const [isDirty, setIsDirty] = useState(false);
  const [currentBlocks, setCurrentBlocks] = useState<Block[]>([]);
  const originalTextById = useRef<Map<string, string>>(new Map());
  const isContentLoaded = useRef(false);
  const isDirtyRef = useRef(false);
  // Typed loosely (matching segmentsToBlocks/buildBlockContent's `any[]` content
  // above) to avoid fighting BlockNote's block-schema generics for what's just a
  // handful of imperative calls (document lookup, updateBlock).
  const editorRef = useRef<any>(null);
  const speakerNameById = useRef<Map<string, string | undefined>>(new Map());

  const handleEditorReady = useCallback((editor: any) => {
    editorRef.current = editor;
  }, []);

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
    isContentLoaded.current = false;
    setIsDirty(false);

    // Delay to ensure editor has finished rendering before allowing onChange to mark dirty
    const timeout = setTimeout(() => {
      isContentLoaded.current = true;
    }, 100);
    return () => clearTimeout(timeout);
  }, [transcripts]);

  // The editor is uncontrolled (initialContent only applies once), so a speaker
  // rename made elsewhere (e.g. the header badge) never reaches already-rendered
  // blocks on its own. Patch just the bold name prefix into each affected block,
  // preserving whatever body text -- saved or not -- is currently there.
  useEffect(() => {
    const editor = editorRef.current;
    let patchedAny = false;

    transcripts.forEach(t => {
      const hadPrev = speakerNameById.current.has(t.id);
      const prevName = speakerNameById.current.get(t.id);
      speakerNameById.current.set(t.id, t.speaker_name);

      if (!hadPrev || prevName === t.speaker_name || !editor) {
        return;
      }

      const block = editor.document.find((b: any) => b.id === t.id);
      if (!block) {
        return;
      }

      const { bodyText } = splitBlockContent(block);

      // Suppress the editor's own onChange for this programmatic update --
      // it isn't a user edit and shouldn't mark the panel dirty.
      const wasContentLoaded = isContentLoaded.current;
      isContentLoaded.current = false;
      editor.updateBlock(t.id, { content: buildBlockContent(t, bodyText) });
      isContentLoaded.current = wasContentLoaded;

      patchedAny = true;
    });

    if (patchedAny && editor) {
      setCurrentBlocks(editor.document);
    }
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

    const textUpdates: { id: string; text: string }[] = [];
    const speakerReassignments: { id: string; name: string }[] = [];

    currentBlocks
      .filter(b => originalTextById.current.has(b.id))
      .forEach(b => {
        const { boldText, bodyText } = splitBlockContent(b);

        // The bold prefix is "SpeakerName: [MM:SS] " (or just "[MM:SS] " with no
        // speaker). Editing the name portion in place reassigns this one segment
        // to that speaker rather than being part of the transcript body -- find
        // the timestamp inside the edited prefix and treat whatever precedes it
        // as the (possibly new) speaker name.
        const timestampMatch = boldText.match(TIMESTAMP_RE);
        if (timestampMatch) {
          const namePart = boldText.slice(0, timestampMatch.index).replace(/:\s*$/, '').trim();
          const currentName = (speakerNameById.current.get(b.id) ?? '').trim();
          if (namePart && namePart !== currentName) {
            speakerReassignments.push({ id: b.id, name: namePart });
          }
        }

        if (bodyText !== originalTextById.current.get(b.id)) {
          textUpdates.push({ id: b.id, text: bodyText });
        }
      });

    if (textUpdates.length === 0 && speakerReassignments.length === 0) {
      setIsDirty(false);
      return;
    }

    try {
      if (textUpdates.length > 0) {
        await onSaveSegments(textUpdates);
        textUpdates.forEach(u => originalTextById.current.set(u.id, u.text));
      }
      if (speakerReassignments.length > 0) {
        await Promise.all(speakerReassignments.map(r => onReassignSpeaker(r.id, r.name)));
      }
      setIsDirty(false);
    } catch {
      // Keep isDirty true so the debounced save retries on the next edit/flush.
    }
  }, [isDirty, currentBlocks, onSaveSegments, onReassignSpeaker]);

  const debouncedSave = useDebouncedCallback(handleSave, {
    wait: AUTOSAVE_WAIT_MS,
    maxWait: AUTOSAVE_MAX_WAIT_MS,
  });

  // Covers edits left dirty by a failed save, which the debounced flush above cannot see.
  useSaveOnUnmount(isDirty, handleSave);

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
          onEditorReady={handleEditorReady}
          editable={true}
        />
      </div>
    </div>
  );
});

TranscriptEditorView.displayName = 'TranscriptEditorView';
