'use client';

import { Mic } from 'lucide-react';
import { useImportDialog } from '@/contexts/ImportDialogContext';

/**
 * iPad/Mac detail pane before anything is recorded (the iPhone shows the same
 * headline on Home). The sidebar's Record button starts the first recording.
 */
export function EmptyHomeView() {
  const { openImportDialog } = useImportDialog();

  return (
    <div className="flex flex-1 flex-col items-center justify-center bg-surface px-10 text-center animate-in fade-in duration-200">
      <span className="flex h-[54px] w-[54px] items-center justify-center rounded-full border-[1.5px] border-hairline text-ink-muted">
        <Mic aria-hidden className="h-[22px] w-[22px]" strokeWidth={1.8} />
      </span>
      <h2 className="mt-[22px] text-[27px] font-bold leading-[1.15] tracking-[-0.03em] text-ink">
        Record your first meeting
      </h2>
      <p className="mt-[11px] max-w-[460px] font-serif text-[17px] leading-normal text-ink-secondary">
        Press Record in the sidebar. The first one takes about a minute to write up afterwards.
      </p>
      <button
        type="button"
        onClick={() => openImportDialog()}
        className="mt-[22px] rounded-full border-[1.5px] border-hairline px-[18px] py-2.5 text-[14px] font-semibold text-ink transition-colors hover:border-ink-muted hover:bg-surface-raised"
      >
        Import audio you already have
      </button>
    </div>
  );
}
