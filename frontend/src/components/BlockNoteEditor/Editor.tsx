"use client";

import { useEffect } from "react";
import type { PartialBlock, Block } from "@blocknote/core";
import { useCreateBlockNote } from "@blocknote/react";
import { BlockNoteView } from "@blocknote/shadcn";
import "@blocknote/shadcn/style.css";
import "@blocknote/core/fonts/inter.css";

// `next/dynamic` doesn't forward refs to the loaded component (its wrapper is a
// plain function component), so callers that need imperative access to the
// underlying BlockNote editor (e.g. to patch a block's content without going
// through initialContent, which only applies once) use this callback instead.
// Typed as `any` -- BlockNote's block-schema generics are too strict to name
// usefully here for what callers use as a handful of imperative calls.
interface EditorProps {
  initialContent?: Block[];
  onChange?: (blocks: Block[]) => void;
  editable?: boolean;
  onEditorReady?: (editor: any) => void;
}

export default function Editor({ initialContent, onChange, editable = true, onEditorReady }: EditorProps) {
  console.log('📝 EDITOR: Initializing BlockNote editor with blocks:', {
    hasContent: !!initialContent,
    blocksCount: initialContent?.length || 0,
    editable
  });

  const editor = useCreateBlockNote({
    initialContent: initialContent?.length ? (initialContent as PartialBlock[]) : undefined,
  });

  console.log('📝 EDITOR: BlockNote editor created successfully');

  useEffect(() => {
    onEditorReady?.(editor);
  }, [editor, onEditorReady]);

  // Handle content changes
  useEffect(() => {
    if (!onChange) return;

    const handleChange = () => {
      console.log('📝 EDITOR: Content changed, notifying parent...', {
        blocksCount: editor.document.length
      });
      onChange(editor.document);
    };

    const unsubscribe = editor.onChange(handleChange);

    return () => {
      if (typeof unsubscribe === 'function') {
        console.log('📝 EDITOR: Cleaning up onChange listener');
        unsubscribe();
      }
    };
  }, [editor, onChange]);

  return <BlockNoteView editor={editor} editable={editable} theme="light" />;
}
