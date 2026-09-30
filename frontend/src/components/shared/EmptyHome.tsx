import React from 'react';
import { EMPTY_HOME } from '@/lib/firstRun';
import { IosDownloadCard } from '@/components/ios/home/IosDownloadCard';

/**
 * Home before anything is recorded (design handoff v5, "Empty state"): one serif line,
 * and the speech-model download while there is one. Record and Import are already on
 * screen (the floating pill on the iPhone, the sidebar foot on iPad and Mac), so
 * nothing else is offered here.
 */
export function EmptyHome({
  download,
  onOpenDownload,
  centered = false,
}: {
  download: { percent: number } | null;
  onOpenDownload?: () => void;
  /** The iPad/Mac detail pane centres the line; the iPhone puts it under the header. */
  centered?: boolean;
}) {
  return (
    <div className={`flex flex-1 animate-fade flex-col gap-4 ${centered ? 'items-center justify-center p-[60px]' : 'pt-11'}`}>
      <p
        className={`font-serif leading-[1.5] text-ink-muted [text-wrap:pretty] ${
          centered ? 'max-w-[420px] text-center text-[21px]' : 'text-[17px]'
        }`}
      >
        {EMPTY_HOME.line}
      </p>
      {download && (
        <IosDownloadCard percent={download.percent} onOpen={onOpenDownload} className={centered ? 'max-w-[420px]' : ''} />
      )}
    </div>
  );
}
