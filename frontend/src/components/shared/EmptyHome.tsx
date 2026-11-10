import React from 'react';
import { EMPTY_HOME } from '@/lib/firstRun';
import { deviceWordNow } from '@/hooks/usePlatform';
import { IosDownloadCard } from '@/components/ios/home/IosDownloadCard';

/**
 * Home before anything is recorded (design handoff v5.1, "Nothing here yet"): a title, one serif line,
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
      <div className={centered ? 'max-w-[420px] text-center' : ''}>
        <h2 className={`font-bold tracking-[-0.03em] text-fg ${centered ? 'text-[2.125rem]' : 'text-[1.75rem]'}`}>
          {EMPTY_HOME.title}
        </h2>
        <p
          className={`mt-3 font-serif leading-[1.5] text-lede [text-wrap:pretty] ${
            centered ? 'text-[1.3125rem]' : 'text-[1.1875rem]'
          }`}
        >
          {EMPTY_HOME.body(deviceWordNow())}
        </p>
      </div>
      {download && (
        <IosDownloadCard percent={download.percent} onOpen={onOpenDownload} className={centered ? 'max-w-[420px]' : ''} />
      )}
    </div>
  );
}
