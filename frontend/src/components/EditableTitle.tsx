'use client';

import { useRef, useLayoutEffect } from 'react';

// Matches text-2xl's line-height (2rem), so the textarea's auto-resize can snap to
// exact line multiples instead of trusting the browser's raw (often slightly inflated) scrollHeight.
const TITLE_LINE_HEIGHT_PX = 32;

interface EditableTitleProps {
  title: string;
  isEditing: boolean;
  onStartEditing: () => void;
  onFinishEditing: () => void;
  onChange: (value: string) => void;
  onDelete?: () => void;
  // Overrides the default text-2xl/font-bold sizing (e.g. for smaller inline chip usage).
  sizeClassName?: string;
}

// Finds the character offset within `container`'s text that corresponds to a click point,
// so the textarea that replaces it on edit can start with the cursor in the same spot.
function getCaretOffsetFromPoint(x: number, y: number, container: HTMLElement): number | null {
  const doc = document as Document & {
    caretRangeFromPoint?: (x: number, y: number) => Range | null;
    caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null;
  };

  let range: Range | null = null;
  if (doc.caretRangeFromPoint) {
    range = doc.caretRangeFromPoint(x, y);
  } else if (doc.caretPositionFromPoint) {
    const pos = doc.caretPositionFromPoint(x, y);
    if (pos) {
      range = document.createRange();
      range.setStart(pos.offsetNode, pos.offset);
    }
  }
  if (!range) return null;

  const preRange = document.createRange();
  preRange.selectNodeContents(container);
  preRange.setEnd(range.startContainer, range.startOffset);
  return preRange.toString().length;
}

export const EditableTitle: React.FC<EditableTitleProps> = ({
  title,
  isEditing,
  onStartEditing,
  onFinishEditing,
  onChange,
  onDelete,
  sizeClassName = 'text-2xl font-bold',
}) => {
  const titleInputRef = useRef<HTMLTextAreaElement>(null);
  const clickOffsetRef = useRef<number | null>(null);

  const handleTitleClick = (e: React.MouseEvent<HTMLHeadingElement>) => {
    clickOffsetRef.current = getCaretOffsetFromPoint(e.clientX, e.clientY, e.currentTarget);
    onStartEditing();
  };

  // Auto-resize textarea height based on content, and restore the cursor to where the user clicked
  useLayoutEffect(() => {
    if (titleInputRef.current && isEditing) {
      const el = titleInputRef.current;
      el.style.height = 'auto';
      // Round to a multiple of the line height (matches text-2xl's leading, same as the
      // read-mode <h1>) rather than trusting raw scrollHeight, which browsers tend to
      // overreport by a couple of px for textareas vs. a plain block element.
      const lines = Math.max(1, Math.round(el.scrollHeight / TITLE_LINE_HEIGHT_PX));
      el.style.height = `${lines * TITLE_LINE_HEIGHT_PX}px`;

      if (clickOffsetRef.current !== null) {
        const pos = Math.min(clickOffsetRef.current, el.value.length);
        el.setSelectionRange(pos, pos);
        clickOffsetRef.current = null;
      }
    }
  }, [title, isEditing]);

  return isEditing ? (
    <div className="flex-1">
      <textarea
        ref={titleInputRef}
        value={title}
        onChange={(e) => onChange(e.target.value)}
        onBlur={onFinishEditing}
        onKeyDown={(e) => {
          // Allow Enter for new line only with Shift key
          if (e.key === 'Enter' && !e.shiftKey) {
            e.preventDefault();
            onFinishEditing();
          }
        }}
        className={`block ${sizeClassName} bg-transparent focus:outline-none px-1 w-full resize-none overflow-hidden`}
        style={{ minWidth: '300px' }}
        autoFocus
        rows={1}
      />
    </div>
  ) : (
    <div className="group inline-flex items-center space-x-2">
      <h1
        className={`${sizeClassName} cursor-pointer rounded px-1 whitespace-pre-wrap`}
        onClick={handleTitleClick}
      >
        {title}
      </h1>
      <div className="flex space-x-1">
        <button 
          onClick={onStartEditing}
          className="opacity-0 group-hover:opacity-100 transition-opacity duration-200 p-1 hover:bg-muted rounded"
          title="Edit section title"
        >
          <svg 
            xmlns="http://www.w3.org/2000/svg" 
            width="16" 
            height="16" 
            viewBox="0 0 24 24" 
            fill="none" 
            stroke="currentColor" 
            strokeWidth="2" 
            strokeLinecap="round" 
            strokeLinejoin="round"
          >
            <path d="M17 3a2.828 2.828 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5L17 3z" />
          </svg>
        </button>
        {onDelete && (
          <button 
            onClick={onDelete}
            className="opacity-0 group-hover:opacity-100 transition-opacity duration-200 p-1 hover:bg-muted rounded text-red-600"
            title="Delete section"
          >
            <svg 
              xmlns="http://www.w3.org/2000/svg" 
              width="16" 
              height="16" 
              viewBox="0 0 24 24" 
              fill="none" 
              stroke="currentColor" 
              strokeWidth="2" 
              strokeLinecap="round" 
              strokeLinejoin="round"
            >
              <path d="M3 6h18" />
              <path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6" />
              <path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2" />
            </svg>
          </button>
        )}
      </div>
    </div>
  );
};
