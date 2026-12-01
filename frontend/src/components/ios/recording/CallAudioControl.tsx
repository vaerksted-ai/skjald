'use client';

import React, { useState } from 'react';
import { PhoneIncoming } from 'lucide-react';
import { useCallAudio } from '@/hooks/useCallAudio';
import { CALL_AUDIO_SHEET_HINT, callAudioView } from '@/lib/callAudio';
import { BlipDot } from './recordingUi';

/**
 * "Capture call audio" on the recording screen (iPhone and iPad; docs/IOS_SYSTEM_AUDIO.md).
 * Renders nothing unless this is an iOS build that carries the broadcast extension and a
 * recording is running. The button opens iOS's own "Start Broadcast" sheet; the status line
 * follows the broadcast, which is started and ended outside the app.
 */
export function CallAudioControl({ recording, phone }: { recording: boolean; phone: boolean }) {
  const { status, start } = useCallAudio(recording);
  const [error, setError] = useState<string | null>(null);
  const [asked, setAsked] = useState(false);
  const view = callAudioView(status, recording);
  if (!view.visible) return null;

  return (
    <section
      aria-label="Call audio"
      className={`mb-4 flex flex-col items-center gap-2 text-center ${phone ? 'px-7' : 'px-10'}`}
    >
      {view.action ? (
        <button
          type="button"
          onClick={async () => {
            setError(null);
            setAsked(true);
            setError(await start());
          }}
          className="flex min-h-11 items-center gap-2 rounded-full border-[0.5px] border-on-sunset/40 bg-on-sunset/[0.14] px-4 text-[0.875rem] font-semibold text-on-sunset on-sunset-glass transition-colors hover:bg-on-sunset/25 active:scale-[0.97]"
        >
          <PhoneIncoming aria-hidden className="h-4 w-4" strokeWidth={2} />
          {view.action}
        </button>
      ) : (
        <div role="status" className="flex min-h-11 items-center gap-2 font-mono text-eyebrow uppercase text-on-sunset">
          <BlipDot className="bg-on-sunset" />
          Call audio on
        </div>
      )}
      <p className="max-w-[320px] text-[0.8125rem] leading-[1.4] text-on-sunset/90 [text-wrap:pretty]">
        {error ?? (asked && view.action ? CALL_AUDIO_SHEET_HINT : view.line)}
      </p>
    </section>
  );
}
