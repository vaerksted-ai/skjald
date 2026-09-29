'use client';

import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { format } from 'date-fns';
import { Lock } from 'lucide-react';
import { toast } from 'sonner';
import { Eyebrow } from '../iosUi';
import { IosDeleteDialog } from '../home/IosDeleteDialog';

export type Period = '7d' | '30d' | '90d' | 'keep';

export const PERIOD_LABEL: Record<Period, string> = {
  '7d': '7 days',
  '30d': '30 days',
  '90d': '90 days',
  keep: 'Keep',
};

export interface RetentionView {
  settings: { audio: Period; text: Period; deleteAudioAfterOutcome: boolean };
  nextCount: number;
  nextDate: string | null;
  holds: { id: string; title: string; heldAt: string | null }[];
}

interface Impact {
  sessions: number;
  recordings: number;
}

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** "Delete 12 sessions and 3 recordings now?" */
function impactHeading({ sessions, recordings }: Impact): string {
  const parts = [
    sessions > 0 ? plural(sessions, 'session', 'sessions') : null,
    recordings > 0 ? plural(recordings, 'recording', 'recordings') : null,
  ].filter(Boolean);
  return `Delete ${parts.join(' and ')} now?`;
}

/** "Recordings 30 days · text keep" (Settings row meta). */
export function retentionSummary(v: RetentionView): string {
  return `Recordings ${PERIOD_LABEL[v.settings.audio].toLowerCase()} · text ${PERIOD_LABEL[v.settings.text].toLowerCase()}`;
}

function Segmented({ value, onPick, label }: { value: Period; onPick: (p: Period) => void; label: string }) {
  return (
    <div
      role="radiogroup"
      aria-label={label}
      className="flex gap-[5px] rounded-[13px] border-[0.5px] border-ink/[0.14] bg-surface-raised/90 p-[3px]"
    >
      {(Object.keys(PERIOD_LABEL) as Period[]).map((p) => (
        <button
          key={p}
          type="button"
          role="radio"
          aria-checked={p === value}
          onClick={() => onPick(p)}
          className={`min-h-9 flex-1 rounded-icon px-1 py-[9px] text-[14px] font-semibold ${
            p === value ? 'bg-surface text-ink shadow-[0_1px_2px_rgba(17,17,16,0.10)]' : 'text-ink-secondary'
          }`}
        >
          {PERIOD_LABEL[p]}
        </button>
      ))}
    </div>
  );
}

function nextLine(v: RetentionView): string {
  const { audio, text } = v.settings;
  if (audio === 'keep' && text === 'keep') {
    return 'Nothing is scheduled. Everything stays until you delete it — and the storage line will grow.';
  }
  const textPart =
    text === 'keep' ? 'transcripts kept indefinitely' : `transcripts ${PERIOD_LABEL[text].toLowerCase()} after that`;
  if (v.nextCount > 0 && v.nextDate) {
    return `Next: ${v.nextCount} ${v.nextCount === 1 ? 'recording' : 'recordings'} deleted on ${format(new Date(v.nextDate), 'd MMMM')}, ${textPart}. Sessions on hold are skipped.`;
  }
  return `No recordings are due yet; ${textPart}. Sessions on hold are skipped.`;
}

/**
 * Keep & delete (design prototype): two independent schedules, what goes
 * next, and holds. Nothing is deleted until a schedule is chosen.
 */
export function IosRetentionScreen() {
  const [view, setView] = useState<RetentionView | null>(null);
  const [pending, setPending] = useState<{ patch: { audio?: Period; text?: Period }; impact: Impact } | null>(null);

  const load = useCallback(() => {
    invoke<RetentionView>('api_get_retention').then(setView).catch(console.error);
  }, []);
  useEffect(load, [load]);

  const apply = async (patch: { audio?: Period; text?: Period }) => {
    try {
      setView(await invoke<RetentionView>('api_set_retention', patch));
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
  };

  // A shorter schedule deletes right away; say what, and ask, before it does.
  const set = async (patch: { audio?: Period; text?: Period }) => {
    try {
      const impact = await invoke<Impact>('api_preview_retention', patch);
      if (impact.sessions > 0 || impact.recordings > 0) setPending({ patch, impact });
      else await apply(patch);
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
  };

  const toggleHold = async (id: string, held: boolean) => {
    await invoke('api_set_hold', { meetingId: id, held }).catch((e) => toast.error(String(e)));
    load();
  };

  if (!view) return null;

  return (
    <div className="px-5 pb-12 pt-6">
      <p className="font-serif text-[17px] leading-normal text-ink-secondary">
        Storage limitation, made literal. Skjald forgets on a schedule you set, and tells you what goes next.
      </p>

      <Eyebrow className="pb-2.5 pt-[26px]">Recordings</Eyebrow>
      <Segmented label="Recordings" value={view.settings.audio} onPick={(audio) => set({ audio })} />
      <Eyebrow className="pb-2.5 pt-6">Transcripts &amp; outcomes</Eyebrow>
      <Segmented label="Transcripts and outcomes" value={view.settings.text} onPick={(text) => set({ text })} />

      <div className="mt-3.5 flex items-start gap-2.5 rounded-field border border-hairline bg-surface-raised p-3.5">
        <span aria-hidden className="mt-1.5 h-2 w-2 shrink-0 rounded-full bg-accent" />
        <span className="flex-1 text-[14px] leading-normal text-ink">{nextLine(view)}</span>
      </div>

      {view.holds.length > 0 && (
        <>
          <Eyebrow className="pb-0.5 pt-7">On hold · never auto-deleted</Eyebrow>
          {view.holds.map((h) => (
            <button
              key={h.id}
              type="button"
              onClick={() => toggleHold(h.id, !h.heldAt)}
              className="flex w-full items-center gap-3 border-t border-hairline py-[15px] text-left active:bg-surface-raised"
            >
              <Lock
                aria-hidden
                className={`h-[15px] w-[15px] shrink-0 ${h.heldAt ? 'text-accent' : 'text-hairline'}`}
                strokeWidth={2}
              />
              <span className="min-w-0 flex-1">
                <span className="block truncate text-[15.5px] font-semibold text-ink">{h.title}</span>
                <span className="mt-1 block font-mono text-meta uppercase tracking-[0.06em] text-ink-muted">
                  {h.heldAt ? `Held since ${format(new Date(h.heldAt), 'd MMMM')}` : 'Follows the schedule'}
                </span>
              </span>
              <span className="shrink-0 text-[14px] font-semibold text-accent">{h.heldAt ? 'Lift' : 'Hold'}</span>
            </button>
          ))}
        </>
      )}
      <p className="border-t border-hairline pt-5 text-[14.5px] leading-normal text-ink-secondary">
        A hold survives the schedule, a wipe and a restore. Use it when a session is evidence.
      </p>

      <IosDeleteDialog
        title={pending ? '' : null}
        heading={pending ? impactHeading(pending.impact) : undefined}
        body="This happens now and cannot be undone. Sessions on hold are skipped. Anything already sent stays where it went."
        onKeep={() => setPending(null)}
        onDelete={() => {
          const p = pending;
          setPending(null);
          if (p) apply(p.patch);
        }}
      />
    </div>
  );
}
