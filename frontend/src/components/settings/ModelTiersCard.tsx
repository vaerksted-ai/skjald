'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { emit } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { useConfig } from '@/contexts/ConfigContext';
import {
  HVISKE_MODEL,
  LARGE_WRITER_NOTE,
  activeTier,
  speechTiers,
  tierLine,
  writerTiers,
  type Tier,
  type TierModel,
  type TierStatus,
  type Tiers,
} from '@/lib/modelTiers';
import { builtinStatus, engineStatus, type BuiltinStatus, type EngineStatus } from './modelRows';
import { RowButton, SegmentedControl, SettingsCard, SettingsNote } from './rows';

const TIER_OPTIONS = [
  { value: 'standard', label: 'Standard' },
  { value: 'large', label: 'Large' },
] as const;
const DANISH_OPTION = { value: 'danish', label: 'Danish' } as const;
const TIER_LABEL: Record<Tier, string> = { standard: 'Standard', large: 'Large', danish: 'Danish' };

/** One toast slot for this card, so a new message replaces the last and leaving the screen clears it. */
const MODEL_TOAST = 'models-card';

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The hviske download rejects with `{ code, message }` as JSON; show the sentence, else the plain error. */
function downloadMessage(e: unknown): string {
  const text = message(e);
  try {
    const parsed = JSON.parse(text) as { message?: string };
    if (parsed.message) return parsed.message;
  } catch {
    /* Not JSON: an ordinary error. */
  }
  return text;
}

function toTierStatus(state: ReturnType<typeof engineStatus>['state'], progress: number): TierStatus {
  if (state === 'available') return { kind: 'ready' };
  if (state === 'downloading') return { kind: 'downloading', progress };
  if (state === 'error' || state === 'corrupted') return { kind: 'error' };
  return { kind: 'missing' };
}

/** One row: Transcriber or Writer, with its Standard / Large choice and the state of each. */
function TierRow({
  title,
  tiers,
  current,
  statusOf,
  onChoose,
  onCancel,
  note,
  switching,
}: {
  title: string;
  tiers: Tiers;
  current: { provider?: string; model?: string } | null;
  statusOf: (model: TierModel) => TierStatus;
  onChoose: (tier: Tier) => void;
  onCancel: (model: TierModel) => void;
  note?: string;
  /** The tier being switched to: shown selected at once, and the control waits for it. */
  switching: Tier | null;
}) {
  const active = activeTier(current, tiers);
  const rows: [Tier, TierModel][] = [['standard', tiers.standard]];
  if (tiers.large) rows.push(['large', tiers.large]);
  if (tiers.danish) rows.push(['danish', tiers.danish]);
  const downloading = rows.find(([, m]) => statusOf(m).kind === 'downloading');
  return (
    <div className="py-[15px]">
      <div className="text-row-title text-fg">{title}</div>
      <div className="mt-3">
        <SegmentedControl
          label={title}
          options={[...(tiers.large ? TIER_OPTIONS : TIER_OPTIONS.slice(0, 1)), ...(tiers.danish ? [DANISH_OPTION] : [])]}
          value={switching ?? active ?? undefined}
          onValueChange={onChoose}
          disabled={switching !== null}
        />
        {switching && (
          <div role="status" className="mt-2 font-mono text-[0.75rem] text-dim">
            Switching to {TIER_LABEL[switching]}…
          </div>
        )}
      </div>
      <ul className="mt-3 space-y-1.5">
        {rows.map(([tier, model]) => (
          <li key={tier} className="flex items-baseline gap-2 text-[0.8125rem] leading-[1.45] text-ink-muted">
            <span className="w-[68px] shrink-0 font-semibold text-fg">{TIER_LABEL[tier]}</span>
            <span className="min-w-0 flex-1">
              {model.name} · {tierLine(model, statusOf(model), active === tier)}
            </span>
          </li>
        ))}
      </ul>
      {downloading && (
        <div className="mt-2">
          <RowButton onClick={() => onCancel(downloading[1])}>Cancel the download</RowButton>
        </div>
      )}
      {note && active === 'large' && <SettingsNote>{note}</SettingsNote>}
    </div>
  );
}

/**
 * Settings > Models (design handoff, "Settings follow-up: upgrade and models"): the Transcriber and
 * the Writer each have a Standard and a Large model. Choosing Large downloads it first while the
 * old model stays in use, then switches to it; Standard is instant. Standard is what this device
 * recommends, Large is one step up (`lib/modelTiers.ts`).
 */
export function ModelTiersCard({ touch }: { touch: boolean }) {
  const { setTranscriptModelConfig, transcriptModelConfig } = useConfig();
  const [speech, setSpeech] = useState<Tiers | null>(null);
  const [writer, setWriter] = useState<Tiers | null>(null);
  const [writerCurrent, setWriterCurrent] = useState<{ provider?: string; model?: string } | null>(null);
  const [status, setStatus] = useState<Record<string, TierStatus>>({});
  // A Large model that was chosen before it was installed: switch to it when it lands.
  const pending = useRef<{ speech: TierModel | null; writer: TierModel | null }>({ speech: null, writer: null });
  const hviskeInstalled = useRef(false);
  const [switching, setSwitching] = useState<{ speech: Tier | null; writer: Tier | null }>({ speech: null, writer: null });

  useEffect(() => () => void toast.dismiss(MODEL_TOAST), []);

  const key = (m: TierModel) => `${m.provider}:${m.model}`;

  const applySpeech = useCallback(
    async (model: TierModel) => {
      await invoke('api_save_transcript_config', { provider: model.provider, model: model.model, apiKey: null });
      setTranscriptModelConfig((prev) => ({ ...prev, provider: model.provider as 'localWhisper' | 'parakeet' | 'hviske', model: model.model }));
    },
    [setTranscriptModelConfig],
  );

  const applyWriter = useCallback(async (model: TierModel) => {
    const stored = await invoke<{ whisperModel?: string } | null>('api_get_model_config').catch(() => null);
    const config = {
      provider: 'builtin-ai',
      model: model.model,
      whisperModel: stored?.whisperModel ?? 'large-v3',
      apiKey: null,
      ollamaEndpoint: null,
    };
    await invoke('api_save_model_config', config);
    await emit('model-config-updated', config);
    setWriterCurrent({ provider: model.provider, model: model.model });
  }, []);

  /** Reads every tier's state, and finishes a switch that was waiting for its download. */
  const refresh = useCallback(
    async (s: Tiers | null, w: Tiers | null) => {
      if (!s || !w) return;
      const next: Record<string, TierStatus> = {};
      try {
        const whisper = await invoke<{ name: string; status: EngineStatus }[]>('whisper_get_available_models');
        for (const m of whisper) {
          const info = engineStatus(m.status);
          next[`localWhisper:${m.name}`] = toTierStatus(info.state, info.progress);
        }
      } catch {
        /* The engine may not be set up yet; the rows then read as not installed. */
      }
      try {
        const parakeet = await invoke<{ name: string; status: EngineStatus }[]>('parakeet_get_available_models');
        for (const m of parakeet) {
          const info = engineStatus(m.status);
          next[`parakeet:${m.name}`] = toTierStatus(info.state, info.progress);
        }
      } catch {
        /* Parakeet is not on every build. */
      }
      try {
        const builtin = await invoke<{ name: string; status: BuiltinStatus }[]>('builtin_ai_list_models');
        for (const m of builtin) {
          const info = builtinStatus(m.status);
          next[`builtin-ai:${m.name}`] = toTierStatus(info.state, info.progress);
        }
      } catch {
        /* Nothing listed: the rows read as not installed. */
      }
      const hviske = await invoke<{ installed: boolean }>('hviske_status').catch(() => ({ installed: false }));
      hviskeInstalled.current = hviske.installed;
      const hviskeDownload = await invoke<{ downloading: boolean; progress: number }>('hviske_download_progress').catch(() => null);
      next[key(HVISKE_MODEL)] = hviskeInstalled.current
        ? { kind: 'ready' }
        : hviskeDownload?.downloading
          ? { kind: 'downloading', progress: hviskeDownload.progress }
          : { kind: 'missing' };
      setStatus(next);

      for (const kind of ['speech', 'writer'] as const) {
        const wanted = pending.current[kind];
        if (wanted && next[key(wanted)]?.kind === 'ready') {
          pending.current[kind] = null;
          try {
            await (kind === 'speech' ? applySpeech(wanted) : applyWriter(wanted));
            toast.success(`${wanted.name} is ready and in use`, { id: MODEL_TOAST, duration: 3000 });
          } catch (e) {
            toast.error('The model could not be switched', { description: message(e) });
          }
        } else if (wanted && next[key(wanted)]?.kind === 'error') {
          pending.current[kind] = null;
          toast.error(`${wanted.name} could not be downloaded`, { description: 'The earlier model is still in use.' });
        }
      }
    },
    [applySpeech, applyWriter],
  );

  // What this device recommends, and what is in use now.
  useEffect(() => {
    let live = true;
    (async () => {
      const [engine, writerModel, stored] = await Promise.all([
        invoke<{ provider: string; model: string }>('api_get_recommended_transcript_engine'),
        invoke<string>('builtin_ai_get_recommended_model'),
        invoke<{ provider?: string; model?: string } | null>('api_get_model_config').catch(() => null),
      ]);
      if (!live) return;
      const hviske = await invoke<{ installed: boolean }>('hviske_status').catch(() => ({ installed: false }));
      hviskeInstalled.current = hviske.installed;
      // The weights are licence-gated: they are offered for download only to a signed-in Skjald Cloud account
      // (the service then checks the design-partner list). Without one, Danish shows only when the files are here.
      const cloud = await invoke<{ signedIn?: boolean }>('api_cloud_status').catch(() => null);
      const base = speechTiers(engine, touch);
      const s = hviske.installed || cloud?.signedIn ? { ...base, danish: HVISKE_MODEL } : base;
      const w = writerTiers(writerModel);
      setSpeech(s);
      setWriter(w);
      setWriterCurrent(stored);
      await invoke('whisper_init').catch(() => {});
      await refresh(s, w);
    })().catch((e) => console.warn('[models] could not read the recommended models:', e));
    return () => {
      live = false;
    };
  }, [touch, refresh]);

  // While anything downloads (or a switch waits for one), look again every second.
  const busy = Object.values(status).some((s) => s.kind === 'downloading') || !!pending.current.speech || !!pending.current.writer;
  useEffect(() => {
    if (!busy) return;
    const timer = setInterval(() => void refresh(speech, writer), 1000);
    return () => clearInterval(timer);
  }, [busy, refresh, speech, writer]);

  const statusOf = (model: TierModel): TierStatus => status[key(model)] ?? { kind: 'missing' };

  const download = async (model: TierModel) => {
    if (model.provider === 'hviske') {
      await invoke('hviske_download_start');
      return;
    }
    const command =
      model.provider === 'builtin-ai' ? 'builtin_ai_download_model' : model.provider === 'parakeet' ? 'parakeet_download_model' : 'whisper_download_model';
    await invoke(command, { modelName: model.model });
  };

  const choose = (kind: 'speech' | 'writer', tiers: Tiers) => async (tier: Tier) => {
    const model = tier === 'large' ? tiers.large : tier === 'danish' ? tiers.danish : tiers.standard;
    if (!model) return;
    const apply = kind === 'speech' ? applySpeech : applyWriter;
    try {
      if (statusOf(model).kind === 'ready') {
        pending.current[kind] = null;
        // The list under the control says "in use" once this lands; no toast to outlive the screen.
        setSwitching((prev) => ({ ...prev, [kind]: tier }));
        try {
          await apply(model);
        } catch (e) {
          toast.error('The model could not be switched', { description: message(e), id: MODEL_TOAST });
        } finally {
          setSwitching((prev) => ({ ...prev, [kind]: null }));
        }
        return;
      }
      // Not installed: download it, keep the old model meanwhile, switch when it lands. The download
      // command only returns once it is done, so mark it downloading now: that re-renders, starts the
      // polling (progress) and shows the Cancel button.
      pending.current[kind] = model;
      setStatus((prev) => ({ ...prev, [key(model)]: { kind: 'downloading', progress: 0 } }));
      await download(model);
      await refresh(speech, writer);
    } catch (e) {
      // A cancelled download rejects too; that is not an error to report.
      const cancelled = pending.current[kind] !== model;
      pending.current[kind] = null;
      await refresh(speech, writer);
      if (!cancelled) toast.error(`${model.name} could not be downloaded`, { description: downloadMessage(e) });
    }
  };

  const cancel = (kind: 'speech' | 'writer') => async (model: TierModel) => {
    pending.current[kind] = null;
    if (model.provider === 'hviske') {
      await invoke('hviske_download_cancel');
      await refresh(speech, writer);
      return;
    }
    const command =
      model.provider === 'builtin-ai' ? 'builtin_ai_cancel_download' : model.provider === 'parakeet' ? 'parakeet_cancel_download' : 'whisper_cancel_download';
    await invoke(command, { modelName: model.model }).catch((e) => toast.error('Could not cancel', { description: message(e) }));
    await refresh(speech, writer);
  };

  if (!speech || !writer) return null;

  return (
    <SettingsCard title="Models" description="Standard fits this device. Large reads harder audio better, and is a bigger download.">
      <TierRow
        title="Transcriber"
        tiers={speech}
        current={transcriptModelConfig}
        statusOf={statusOf}
        onChoose={choose('speech', speech)}
        onCancel={cancel('speech')}
        switching={switching.speech}
      />
      <div className="border-t border-rule" />
      <TierRow
        title="Writer"
        tiers={writer}
        current={writerCurrent}
        statusOf={statusOf}
        onChoose={choose('writer', writer)}
        onCancel={cancel('writer')}
        note={LARGE_WRITER_NOTE}
        switching={switching.writer}
      />
      <SettingsNote>
        Choosing Large downloads it first. The model in use keeps working until the new one is ready.
      </SettingsNote>
    </SettingsCard>
  );
}
