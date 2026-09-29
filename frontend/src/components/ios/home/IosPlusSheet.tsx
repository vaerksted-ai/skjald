'use client';

import React from 'react';
import { Download } from 'lucide-react';
import { IosSheet } from '../IosSheet';

interface IosPlusSheetProps {
  open: boolean;
  onClose: () => void;
  onRecord: () => void;
  onImport: () => void;
}

/** Plus menu (design handoff §3): Record now / Import audio. */
export function IosPlusSheet({ open, onClose, onRecord, onImport }: IosPlusSheetProps) {
  return (
    <IosSheet open={open} onClose={onClose} label="Record or import">
      <button
        type="button"
        onClick={onRecord}
        className="flex w-full items-center gap-3.5 rounded-card bg-ink px-[18px] py-[17px] text-left text-surface transition-colors active:bg-ink/90"
      >
        <span aria-hidden className="h-2.5 w-2.5 shrink-0 rounded-full bg-record" />
        <span className="flex-1">
          <span className="block text-[16px] font-semibold">Record now</span>
          <span className="mt-0.5 block text-[14px] text-surface/70">The room, or a call on speaker</span>
        </span>
      </button>
      <button
        type="button"
        onClick={onImport}
        className="mt-2.5 flex w-full items-center gap-3.5 rounded-card border-[1.5px] border-hairline px-[18px] py-4 text-left text-ink transition-colors active:border-ink-muted active:bg-surface-raised"
      >
        <Download aria-hidden className="h-[18px] w-[18px] shrink-0" strokeWidth={1.9} />
        <span className="flex-1">
          <span className="block text-[16px] font-semibold">Import audio</span>
          <span className="mt-0.5 block text-[14px] text-ink-secondary">A file from Files, Voice Memos or Mail</span>
        </span>
      </button>
    </IosSheet>
  );
}
