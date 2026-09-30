import React from 'react';
import type { DeviceKind } from '@/hooks/usePlatform';
import { EMPTY_HOME, emptyHomeBody } from '@/lib/firstRun';
import { IosDownloadCard } from '@/components/ios/home/IosDownloadCard';

/** The ink button and the outlined one, 48 px tall (prototype: radius 12, 14.5/600). */
export const EMPTY_PRIMARY =
  'press inline-flex min-h-12 items-center gap-2.5 rounded-button bg-ink px-5 py-[13px] text-[14.5px] font-semibold text-paper transition-colors hover:bg-ink-hover disabled:opacity-60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-paper';
export const EMPTY_SECONDARY =
  'press inline-flex min-h-12 items-center rounded-button border-[1.5px] border-hairline bg-transparent px-[18px] py-3 text-[14.5px] font-semibold text-ink transition-colors hover:border-ink-muted hover:bg-surface focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-paper';

/**
 * Home before anything is recorded (design handoff v4, "Empty library"): the eyebrow, the
 * headline, one serif paragraph, the speech-model download while there is one, and the ways
 * in. The iPhone passes only Import, because Record lives in its floating pill; the iPad and
 * Mac pass Record too.
 */
export function EmptyHome({
  device,
  download,
  onOpenDownload,
  children,
}: {
  device: DeviceKind;
  download: { percent: number } | null;
  onOpenDownload?: () => void;
  children: React.ReactNode;
}) {
  const phone = device === 'iphone';
  return (
    <div
      className={`flex flex-1 animate-fade items-center justify-center ${phone ? 'px-5 py-7' : 'p-[60px]'}`}
    >
      <div className="flex w-full max-w-[520px] flex-col gap-4">
        <div className="font-mono text-eyebrow uppercase text-ink-muted">{EMPTY_HOME.eyebrow}</div>
        <h2 className={`text-ink [text-wrap:pretty] ${phone ? 'text-session-title-phone' : 'text-session-title'}`}>
          {EMPTY_HOME.title}
        </h2>
        <p className="font-serif text-[19px] leading-[1.5] text-ink-secondary [text-wrap:pretty]">{emptyHomeBody(device)}</p>
        {download && <IosDownloadCard percent={download.percent} onOpen={onOpenDownload} className="mt-1.5" />}
        <div className="mt-2 flex flex-wrap gap-2.5">{children}</div>
      </div>
    </div>
  );
}
