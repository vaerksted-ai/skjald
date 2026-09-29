'use client';

import React from 'react';
import { format } from 'date-fns';
import { Lock } from 'lucide-react';
import { RecordingStatus } from '@/contexts/RecordingStateContext';
import type { TranscriptionDrain } from '@/hooks/useTranscriptionDrain';
import { formatDrainEta } from '@/components/TranscriptDrainStatus';
import { deviceWordNow } from '@/hooks/usePlatform';
import type { Transcript } from '@/types';
import type { TypedNote } from '@/lib/recordingSession';
import { formatClock } from '@/components/ios/recording/recordingUi';
import { deskToolbar, InspectorCard } from './deskUi';

const eyebrow = 'mb-0.5 font-mono text-[10px] uppercase tracking-[0.14em] text-ink-muted';

/**
 * After Stop on iPad/Mac (design prototype: `stopRecording` opens the new
 * session with the "Transcribed on device — writing the outcome" banner). The
 * meeting is only saved once the last of the audio is transcribed, so until
 * then this draws that session from what the recording already has - title,
 * the transcript so far, notes and markers - with the banner saying what is
 * being finished. The real session page takes over as soon as it is saved.
 */
export function DeskSavingView({
  status,
  title,
  seconds,
  markers,
  notes,
  transcripts,
  drain,
}: {
  status: RecordingStatus;
  title: string;
  seconds: number;
  markers: number[];
  notes: TypedNote[];
  transcripts: Transcript[];
  drain: TranscriptionDrain;
}) {
  const transcribing = status === RecordingStatus.STOPPING || status === RecordingStatus.PROCESSING_TRANSCRIPTS;

  const progress = [
    drain.completed !== null && drain.total > 0 ? `${Math.min(drain.completed, drain.total)} of ${drain.total}` : null,
    drain.etaSeconds !== null ? formatDrainEta(drain.etaSeconds) : null,
  ]
    .filter(Boolean)
    .join(' · ');
  const banner = drain.skipping
    ? 'Skipping the rest of the transcription — saving the session.'
    : transcribing
      ? `Transcribing the last lines on this ${deviceWordNow()}${progress ? ` — ${progress}` : '…'}`
      : `Transcribed on device — saving the session, then writing the outcome from ${markers.length} ${
          markers.length === 1 ? 'marker' : 'markers'
        }.`;

  const lines = transcripts.filter((t) => t.text.trim());
  const lineAt = (t: number) =>
    [...lines].reverse().find((l) => (l.audio_start_time ?? Infinity) <= t)?.text ?? 'Marked moment';

  return (
    <div className="relative flex min-h-0 flex-1 flex-col bg-surface animate-in fade-in duration-300">
      <div className={`absolute inset-x-0 top-0 z-30 ${deskToolbar}`}>
        <div className="min-w-0">
          <div className="truncate text-[15.5px] font-semibold tracking-[-0.015em] text-ink">{title}</div>
          <div className="mt-0.5 truncate font-mono text-[10.5px] uppercase tracking-[0.08em] text-ink-muted">
            {format(new Date(), 'EEE d MMMM · HH:mm')} · {formatClock(seconds)} recorded
          </div>
        </div>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto pt-[62px]">
        <div
          aria-live="polite"
          className="mx-[26px] mt-5 flex items-center gap-3 rounded-[13px] border-[0.5px] border-accent/[0.28] bg-accent/10 px-4 py-[13px]"
        >
          <span
            aria-hidden
            className="h-3.5 w-3.5 shrink-0 animate-spin rounded-full border-[2.4px] border-accent border-r-transparent motion-reduce:animate-none"
          />
          <span className="flex-1 text-[14px] text-ink">{banner}</span>
          {drain.active && !drain.skipping && (
            <button
              type="button"
              onClick={drain.skip}
              title="The recording is kept; transcribe it again from the session later."
              className="shrink-0 text-[13.5px] font-semibold text-accent hover:text-ink"
            >
              Skip the rest
            </button>
          )}
        </div>

        <div className="flex items-start gap-[34px] px-[26px] pb-[60px] pt-[30px]">
          <div className="min-w-0 max-w-[680px] flex-1">
            <h1 className="text-[34px] font-bold leading-[1.1] tracking-[-0.032em] text-ink">{title}</h1>
            <p className="mt-[18px] font-serif text-[21px] leading-normal text-ink-secondary">
              The outcome is written here once the transcript is complete.
            </p>

            {notes.length > 0 && (
              <>
                <div className={`${eyebrow} mt-[38px]`}>What you typed</div>
                {notes.map((n, i) => (
                  <div key={i} className="flex gap-3.5 border-t border-hairline py-3.5">
                    {n.t >= 0 && (
                      <span className="shrink-0 pt-1 font-mono text-[11.5px] text-accent">{formatClock(n.t)}</span>
                    )}
                    <span className="flex-1 text-[17px] leading-[1.45] text-ink">{n.text}</span>
                  </div>
                ))}
              </>
            )}

            {lines.length > 0 && (
              <>
                <div className={`${eyebrow} mt-[38px]`}>Transcript so far</div>
                <div className="flex flex-col gap-3.5 border-t border-hairline pt-4">
                  {lines.map((l) => (
                    <div key={l.id} className="flex gap-4">
                      <span className="shrink-0 pt-[5px] font-mono text-[11.5px] text-ink-muted">
                        {l.audio_start_time != null ? formatClock(l.audio_start_time) : ''}
                      </span>
                      <span className="flex-1 text-[17.5px] leading-[1.55] text-ink">{l.text}</span>
                    </div>
                  ))}
                </div>
              </>
            )}
          </div>

          <aside className="hidden w-[284px] shrink-0 flex-col gap-3 min-[1180px]:flex">
            {notes.length > 0 && (
              <InspectorCard title="Your notes">
                <div className="mt-1.5 flex flex-col">
                  {notes.map((n, i) => (
                    <div key={i} className="flex items-baseline gap-2.5 border-t border-ink/10 py-[9px]">
                      {n.t >= 0 && <span className="shrink-0 font-mono text-[10.5px] text-accent">{formatClock(n.t)}</span>}
                      <span className="flex-1 text-[13.5px] leading-[1.4] text-ink">{n.text}</span>
                    </div>
                  ))}
                </div>
              </InspectorCard>
            )}
            {markers.length > 0 && (
              <InspectorCard title="Your markers">
                <div className="mt-1.5 flex flex-col">
                  {markers.map((t, i) => (
                    <div key={i} className="flex items-baseline gap-2.5 border-t border-ink/10 py-[9px]">
                      <span className="font-mono text-[10.5px] text-ink-muted">{formatClock(t)}</span>
                      <span className="line-clamp-2 text-[13.5px] leading-[1.35] text-ink">{lineAt(t)}</span>
                    </div>
                  ))}
                </div>
              </InspectorCard>
            )}
            <InspectorCard title="Where it lives">
              <div className="mt-2.5 flex items-center gap-[9px] text-[13.5px] text-ink">
                <Lock aria-hidden className="h-3.5 w-3.5 text-accent" strokeWidth={2} />
                <span>This {deviceWordNow()} only</span>
              </div>
              <p className="mt-2 text-[12.5px] leading-[1.45] text-ink-secondary">
                The recording is being saved here. Nothing is sent until you click Send.
              </p>
            </InspectorCard>
          </aside>
        </div>
      </div>
    </div>
  );
}
