'use client';

import React from 'react';
import * as DropdownMenuPrimitive from '@radix-ui/react-dropdown-menu';
import { invoke } from '@tauri-apps/api/core';
import { MoreHorizontal } from 'lucide-react';
import { toast } from 'sonner';
import { deviceKindNow } from '@/hooks/usePlatform';

const item =
  'relative flex min-h-11 cursor-default select-none items-center rounded-[14px] px-3 py-2.5 text-[14.5px] font-semibold text-fg outline-none data-[disabled]:opacity-40 data-[highlighted]:bg-hover';

/** "Show in Finder" on a Mac, "Open the folder" on another desktop; the iPhone and iPad have no folder to open. */
export function folderLabel(kind: ReturnType<typeof deviceKindNow>): string | null {
  if (kind === 'mac') return 'Show in Finder';
  return kind === 'ipad' || kind === 'iphone' ? null : 'Open the folder';
}

/**
 * The header's overflow menu (design handoff v5): "Write it up again" (the outcome format is fixed, so there is no template or language choice
 * here) and "Transcribe and write up again" (the whole recording, when it is still on the device), Show in
 * Finder on the desktop, and the meeting's own housekeeping: its tag, and deleting it.
 */
export function SessionMenu({
  meetingId,
  folderPath,
  busy,
  tag,
  hasRecording,
  onAddRecording,
  onWriteAgain,
  onReprocess,
  onFindSpeakers,
  onRename,
  onTag,
  onDelete,
}: {
  meetingId: string;
  folderPath: string | null;
  /** The outcome is being written, or something else is running on this meeting. */
  busy: boolean;
  tag: string | null;
  /** The meeting has an audio file; when it has none, the menu offers to add one. */
  hasRecording: boolean;
  onAddRecording: () => void;
  onWriteAgain: () => void;
  /** Transcribe the recording again, then write it up again. Needs the recording. */
  onReprocess: () => void;
  /** Work out who is speaking from the recording and label the lines. Needs the recording. */
  onFindSpeakers: () => void;
  onRename: () => void;
  onTag: () => void;
  onDelete: () => void;
}) {
  return (
    <DropdownMenuPrimitive.Root>
      <DropdownMenuPrimitive.Trigger asChild>
        <button
          type="button"
          aria-label="More"
          className="glass press flex h-11 w-11 shrink-0 items-center justify-center text-fg data-[state=open]:bg-seg-on"
        >
          <MoreHorizontal aria-hidden className="h-[18px] w-[18px]" strokeWidth={2} />
        </button>
      </DropdownMenuPrimitive.Trigger>
      <DropdownMenuPrimitive.Portal>
        <DropdownMenuPrimitive.Content
          align="end"
          sideOffset={8}
          collisionPadding={12}
          className="glass-sheet z-50 w-[240px] animate-rise rounded-card-lg p-2 text-fg"
        >
          <DropdownMenuPrimitive.Item disabled={busy} onSelect={onWriteAgain} className={item}>
            Write it up again
          </DropdownMenuPrimitive.Item>
          {hasRecording && (
            <DropdownMenuPrimitive.Item disabled={busy} onSelect={onReprocess} className={item}>
              Transcribe and write up again
            </DropdownMenuPrimitive.Item>
          )}
          {hasRecording && (
            <DropdownMenuPrimitive.Item disabled={busy} onSelect={onFindSpeakers} className={item}>
              Find who spoke
            </DropdownMenuPrimitive.Item>
          )}
          <DropdownMenuPrimitive.Item onSelect={onRename} className={item}>
            Rename
          </DropdownMenuPrimitive.Item>
          <DropdownMenuPrimitive.Item onSelect={onTag} className={item}>
            <span className="flex-1">{tag ? 'Change the tag' : 'Tag this meeting'}</span>
            {tag && <span className="max-w-[45%] truncate font-mono text-[12px] text-dim">{tag}</span>}
          </DropdownMenuPrimitive.Item>
          {!hasRecording && (
            <DropdownMenuPrimitive.Item onSelect={onAddRecording} className={item}>
              Add the recording
            </DropdownMenuPrimitive.Item>
          )}
          {folderPath && folderLabel(deviceKindNow()) && (
            <DropdownMenuPrimitive.Item
              onSelect={() => {
                invoke('open_meeting_folder', { meetingId }).catch((e) =>
                  toast.error('The folder could not be opened', { description: String(e) }),
                );
              }}
              className={item}
            >
              {folderLabel(deviceKindNow())}
            </DropdownMenuPrimitive.Item>
          )}
          <DropdownMenuPrimitive.Separator className="mx-1 my-1 h-px bg-rule" />
          <DropdownMenuPrimitive.Item onSelect={onDelete} className={`${item} text-pink`}>
            Delete this meeting
          </DropdownMenuPrimitive.Item>
        </DropdownMenuPrimitive.Content>
      </DropdownMenuPrimitive.Portal>
    </DropdownMenuPrimitive.Root>
  );
}
