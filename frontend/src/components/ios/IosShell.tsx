'use client';

import React, { useEffect, useState } from 'react';
import { usePathname } from 'next/navigation';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { IosTopNav } from './IosTopNav';
import { IosRecordBar } from './IosRecordBar';
import { IosSearchSheet } from './IosSearchSheet';

/**
 * App shell for iPhone: the desktop sidebar is replaced by a top navigation bar, and
 * the recording controls it used to host move to a floating bar at the bottom.
 *
 * Pages render inside a scroll container rather than against the viewport, so their
 * `h-screen` roots are re-pointed at this container by the `.ios-shell` rule in
 * globals.css - otherwise every page would be a full viewport tall *below* the nav bar.
 */
export function IosShell({ children }: { children: React.ReactNode }) {
  const pathname = usePathname();
  const { isRecording } = useRecordingState();
  const [isSearchOpen, setIsSearchOpen] = useState(false);

  // env(safe-area-inset-*) is always 0 unless the viewport opts into the full screen,
  // which would otherwise put the nav bar under the notch and the record bar under the
  // home indicator. Next injects the viewport tag itself, so patch it rather than
  // declaring a second one.
  useEffect(() => {
    let meta = document.querySelector<HTMLMetaElement>('meta[name="viewport"]');
    if (!meta) {
      meta = document.createElement('meta');
      meta.name = 'viewport';
      meta.content = 'width=device-width, initial-scale=1';
      document.head.appendChild(meta);
    }
    if (!meta.content.includes('viewport-fit')) {
      meta.content = `${meta.content}, viewport-fit=cover`;
    }
  }, []);

  // The record bar belongs to the sessions screen, but stays reachable everywhere while
  // a recording is running so it can always be paused or stopped.
  const showRecordBar = pathname === '/' || isRecording;

  return (
    <div className="ios-shell relative flex h-[100dvh] flex-col overflow-hidden bg-background">
      <IosTopNav onOpenSearch={() => setIsSearchOpen(true)} />

      <main
        className="relative min-h-0 flex-1 overflow-y-auto"
        style={{
          paddingBottom: showRecordBar
            ? 'calc(env(safe-area-inset-bottom) + 96px)'
            : 'env(safe-area-inset-bottom)',
        }}
      >
        {children}
      </main>

      {showRecordBar && <IosRecordBar />}

      {isSearchOpen && <IosSearchSheet onClose={() => setIsSearchOpen(false)} />}
    </div>
  );
}
