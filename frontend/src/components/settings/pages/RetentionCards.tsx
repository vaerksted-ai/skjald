'use client';

import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import type { TimelineSession } from '@/lib/timeline';
import { sessionService, type RetentionPeriod } from '@/services/sessionService';
import { ButtonRow, ChipsRow, SettingsCard, SwitchRow, ValueRow } from '../rows';
import {
  FREE_UP_BODY,
  FREE_UP_HEADING,
  IMPACT_BODY,
  RETENTION_OPTIONS,
  hasImpact,
  holdCandidates,
  holdDescription,
  impactHeading,
  nextLine,
  parseRetentionPeriod,
  storageLine,
  type RetentionImpact,
  type RetentionView,
  type StorageView,
} from '../retention';
import { ConfirmDialog, HoldPickerDialog } from './RetentionDialogs';

type SchedulePatch = { audio?: RetentionPeriod; text?: RetentionPeriod };

interface PendingChange {
  patch: SchedulePatch;
  impact: RetentionImpact;
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/**
 * Privacy & data > "Keep & delete" and "On hold · never auto-deleted" (design rows in
 * PrivacyPage). A schedule applies at once, so a shorter one first asks what it would delete
 * (`api_preview_retention`) and waits for a yes. The hold list is the backend's: held sessions,
 * then the next few due for deletion, each with its own Hold button; "Hold a session" reaches
 * every other session.
 */
export function RetentionCards() {
  const [view, setView] = useState<RetentionView | null>(null);
  const [storage, setStorage] = useState<StorageView | null>(null);
  const [sessions, setSessions] = useState<TimelineSession[]>([]);
  const [pending, setPending] = useState<PendingChange | null>(null);
  const [freeing, setFreeing] = useState(false);
  const [freed, setFreed] = useState(false);
  const [picking, setPicking] = useState(false);

  const load = useCallback(() => {
    invoke<RetentionView>('api_get_retention').then(setView).catch(console.error);
    invoke<StorageView>('api_get_storage').then(setStorage).catch(console.error);
    sessionService.getTimeline().then(setSessions).catch(console.error);
  }, []);
  useEffect(load, [load]);

  const apply = async (patch: SchedulePatch | { deleteAudioAfterOutcome: boolean }) => {
    try {
      setView(await invoke<RetentionView>('api_set_retention', patch));
      // A schedule can delete recordings, so the usage line changes too.
      invoke<StorageView>('api_get_storage').then(setStorage).catch(console.error);
    } catch (e) {
      toast.error(message(e));
    }
  };

  // A shorter schedule deletes right away; say what, and ask, before it does.
  const choose = async (patch: SchedulePatch) => {
    try {
      const impact = await invoke<RetentionImpact>('api_preview_retention', patch);
      if (hasImpact(impact)) setPending({ patch, impact });
      else await apply(patch);
    } catch (e) {
      toast.error(message(e));
    }
  };

  const setHold = async (id: string, held: boolean) => {
    try {
      await invoke('api_set_hold', { meetingId: id, held });
    } catch (e) {
      toast.error(message(e));
    }
    load();
  };

  if (!view) return null;

  const { settings } = view;
  const candidates = holdCandidates(sessions, view.holds);

  return (
    <>
      <SettingsCard title="Keep & delete" description="Skjald forgets on the schedule you set.">
        <ChipsRow
          title="Delete audio after"
          options={RETENTION_OPTIONS}
          value={settings.audio}
          onValueChange={(value) => {
            const audio = parseRetentionPeriod(value);
            if (audio) void choose({ audio });
          }}
        />
        <ChipsRow
          title="Delete text after"
          options={RETENTION_OPTIONS}
          value={settings.text}
          onValueChange={(value) => {
            const text = parseRetentionPeriod(value);
            if (text) void choose({ text });
          }}
        />
        <ValueRow title="Next" description={nextLine({ ...settings, nextCount: view.nextCount, nextDate: view.nextDate })} />
        <SwitchRow
          title="Delete audio after the outcome"
          description="Keeps the text, drops the recording."
          checked={settings.deleteAudioAfterOutcome}
          onCheckedChange={(deleteAudioAfterOutcome) => void apply({ deleteAudioAfterOutcome })}
        />
        {freed || storage?.audioBytes ? (
          <ButtonRow
            title="Storage"
            description={storage ? storageLine(storage) : undefined}
            actionLabel={freed ? 'Audio cleared' : 'Free up'}
            disabled={freed}
            onAction={() => setFreeing(true)}
          />
        ) : (
          <ValueRow title="Storage" description={storage ? storageLine(storage) : undefined} />
        )}
      </SettingsCard>

      <SettingsCard
        title="On hold · never auto-deleted"
        description="A hold survives the schedule, a wipe and a restore. Use it when a session is evidence."
      >
        {view.holds.map((hold) => (
          <ButtonRow
            key={hold.id}
            title={hold.title}
            description={holdDescription(hold)}
            actionLabel={hold.heldAt ? 'Lift hold' : 'Hold'}
            onAction={() => void setHold(hold.id, !hold.heldAt)}
          />
        ))}
        {view.holds.length === 0 && candidates.length === 0 && <ValueRow title="Nothing is on hold" />}
        {candidates.length > 0 && (
          <ButtonRow
            title="Hold a session"
            description="Pick one that the schedule must never delete."
            actionLabel="Choose"
            onAction={() => setPicking(true)}
          />
        )}
      </SettingsCard>

      <ConfirmDialog
        open={pending !== null}
        heading={pending ? impactHeading(pending.impact) : ''}
        body={IMPACT_BODY}
        onKeep={() => setPending(null)}
        onConfirm={() => {
          const change = pending;
          setPending(null);
          if (change) void apply(change.patch);
        }}
      />
      <ConfirmDialog
        open={freeing}
        heading={FREE_UP_HEADING}
        body={FREE_UP_BODY}
        onKeep={() => setFreeing(false)}
        onConfirm={async () => {
          setFreeing(false);
          try {
            await invoke('api_free_up_audio');
            setFreed(true);
          } catch (e) {
            toast.error(message(e));
          }
          load();
        }}
      />
      <HoldPickerDialog
        open={picking}
        sessions={candidates}
        onHold={(id) => {
          setPicking(false);
          void setHold(id, true);
        }}
        onClose={() => setPicking(false)}
      />
    </>
  );
}
