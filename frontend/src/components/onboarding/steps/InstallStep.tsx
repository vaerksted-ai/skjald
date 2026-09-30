import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { useOnboarding } from '@/contexts/OnboardingContext';
import type { DeviceKind } from '@/hooks/usePlatform';
import {
  ENGINE_OPTIONS,
  SUMMARY_OPTIONS,
  engineOption,
  engineValue,
  firstRunDeviceName,
  formatMb,
  installBody,
  installButton,
  installPhase,
  installSize,
  installStage,
  installTitle,
  overallPercent,
  PART_NAMES,
  RECORD_MEANWHILE,
  WIFI_ONLY,
  parseEngineValue,
  partLabel,
  summaryOption,
  type InstallPart,
  type PartStatus,
} from '@/lib/firstRun';
import type { ParakeetDownloadProgressEvent } from '@/lib/parakeet';
import { OptionDialog, type DialogOption } from '@/components/settings/OptionDialog';
import { RowButton, SwitchRow } from '@/components/settings/rows';
import { categorizeDownloadError } from '@/components/shared/DownloadProgressToast';
import { cn } from '@/lib/utils';
import { FIRST_RUN_BODY, FIRST_RUN_EYEBROW, PRIMARY_BUTTON } from '../shared';

/**
 * Why a download stopped, from the core's events. The context tracks progress and completion;
 * only failures need listening for here, and any later progress clears them (a retry starts
 * one).
 */
function useDownloadFailures(speechModel: string, outcomeModel: string) {
  const [speech, setSpeech] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<string | null>(null);

  useEffect(() => {
    if (!speechModel) return;
    const failed = (event: { payload: { modelName: string; error: string } }) => {
      if (event.payload.modelName === speechModel) setSpeech(categorizeDownloadError(event.payload.error));
    };
    const unlisten = [
      listen<{ modelName: string; error: string }>('parakeet-model-download-error', failed),
      listen<{ modelName: string; error: string }>('model-download-error', failed),
      listen<ParakeetDownloadProgressEvent>('parakeet-model-download-progress', (event) => {
        if (event.payload.modelName !== speechModel) return;
        setSpeech(event.payload.status === 'cancelled' ? 'Download cancelled' : null);
      }),
      listen<{ modelName: string }>('model-download-progress', (event) => {
        if (event.payload.modelName === speechModel) setSpeech(null);
      }),
    ];
    return () => unlisten.forEach((promise) => promise.then((fn) => fn()));
  }, [speechModel]);

  useEffect(() => {
    if (!outcomeModel) return;
    const unlisten = listen<{ model: string; status: string; error?: string }>('builtin-ai-download-progress', (event) => {
      const { model, status, error } = event.payload;
      if (model !== outcomeModel) return;
      if (status === 'error') setOutcome(categorizeDownloadError(error || 'Download failed'));
      else setOutcome(status === 'cancelled' ? 'Download cancelled' : null);
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [outcomeModel]);

  return { speech, outcome, setSpeech, setOutcome };
}

function PartRow({
  kind,
  part,
  action,
}: {
  kind: 'speech' | 'outcome';
  part: InstallPart;
  action?: React.ReactNode;
}) {
  const ready = part.status === 'ready';
  const failed = part.status === 'failed';
  return (
    <li className="flex min-h-11 items-center gap-3 border-t border-rule py-3.5">
      {/* The dot is cyan once installed and pink while it is coming (prototype). */}
      <span
        aria-hidden
        className={cn(
          'h-2 w-2 shrink-0 rounded-full',
          ready || part.status === 'skipped'
            ? 'bg-cyan shadow-[0_0_8px_rgb(var(--cyan))]'
            : failed || part.status === 'downloading'
              ? 'bg-pink shadow-[0_0_8px_rgb(var(--pink))]'
              : 'bg-dimmer',
        )}
      />
      <span className="min-w-0 flex-1 text-row-title text-fg">{PART_NAMES[kind]}</span>
      <span className={cn('font-mono text-eyebrow uppercase tabular-nums', failed ? 'text-pink' : 'text-dim')}>
        {partLabel(kind, part)}
      </span>
      {action}
    </li>
  );
}

/**
 * Step 2 of 2: fetch the speech model and the language model that writes outcomes. The
 * recommendation (by platform, GPU and, on iPhone and iPad, by RAM) is already chosen; Change
 * swaps it before the download starts, and the switch sets the language model up later
 * instead. Skjald opens once the speech model is in place; the language model may still be
 * arriving, and carries on in the background.
 */
export function InstallStep({ device }: { device: DeviceKind }) {
  const {
    selectedTranscriptProvider,
    selectedTranscriptModel,
    recommendedTranscriptProvider,
    recommendedTranscriptModel,
    setSelectedTranscriptProvider,
    transcriptEngineDownloaded,
    transcriptEngineProgress,
    transcriptEngineProgressInfo,
    selectedSummaryModel,
    recommendedSummaryModel,
    setSelectedSummaryModel,
    summaryModelSkipped,
    setSummaryModelSkipped,
    summaryModelDownloaded,
    summaryModelProgress,
    summaryModelProgressInfo,
    isBackgroundDownloading,
    startBackgroundDownloads,
    retryTranscriptEngineDownload,
    completeOnboarding,
  } = useOnboarding();

  const [startedHere, setStartedHere] = useState(false);
  const [opening, setOpening] = useState(false);
  const [pickSpeech, setPickSpeech] = useState(false);
  const [pickOutcome, setPickOutcome] = useState(false);
  // "Only on Wi-Fi" is the prototype's switch, on by default. No download setting exists in the core
  // yet, so this only remembers the choice on this screen and does not change how downloads run.
  const [wifiOnly, setWifiOnly] = useState(true);
  const touch = device === 'iphone' || device === 'ipad';

  // Default to what this system recommends until the person picks something else.
  useEffect(() => {
    if (!selectedTranscriptProvider && recommendedTranscriptProvider) {
      setSelectedTranscriptProvider(recommendedTranscriptProvider, recommendedTranscriptModel || undefined);
    }
  }, [selectedTranscriptProvider, recommendedTranscriptProvider, recommendedTranscriptModel, setSelectedTranscriptProvider]);
  useEffect(() => {
    if (!summaryModelSkipped && !selectedSummaryModel && recommendedSummaryModel) {
      setSelectedSummaryModel(recommendedSummaryModel);
    }
  }, [summaryModelSkipped, selectedSummaryModel, recommendedSummaryModel, setSelectedSummaryModel]);

  const speechChoice = selectedTranscriptProvider && selectedTranscriptModel ? engineOption(selectedTranscriptProvider, selectedTranscriptModel) : null;
  const outcomeModel = selectedSummaryModel || recommendedSummaryModel;
  const outcomeChoice = outcomeModel ? summaryOption(outcomeModel) : null;
  const failures = useDownloadFailures(speechChoice?.model ?? '', outcomeModel);

  const started = isBackgroundDownloading || startedHere;
  const speechStatus: PartStatus = transcriptEngineDownloaded ? 'ready' : failures.speech ? 'failed' : started ? 'downloading' : 'idle';
  const outcomeStatus: PartStatus = summaryModelSkipped
    ? 'skipped'
    : summaryModelDownloaded
      ? 'ready'
      : failures.outcome
        ? 'failed'
        : started
          ? 'downloading'
          : 'idle';
  const parts: InstallPart[] = [
    {
      mb: transcriptEngineProgressInfo.totalMb || speechChoice?.sizeMb || 0,
      percent: transcriptEngineProgress,
      status: speechStatus,
    },
    {
      mb: summaryModelProgressInfo.totalMb || outcomeChoice?.sizeMb || 0,
      percent: summaryModelProgress,
      status: outcomeStatus,
    },
  ];

  const phase = installPhase({ started, speech: speechStatus, outcome: outcomeStatus });
  const percent = phase === 'ready' ? 100 : overallPercent(parts);
  const button = installButton(phase, percent);
  const canChoose = phase === 'idle';
  const canStart = Boolean(speechChoice) && (summaryModelSkipped || Boolean(outcomeChoice));
  const name = firstRunDeviceName(device);

  const start = useCallback(async () => {
    if (!speechChoice) return;
    setStartedHere(true);
    try {
      await startBackgroundDownloads({
        includeTranscriptEngine: true,
        transcriptProvider: speechChoice.provider,
        transcriptModel: speechChoice.model,
        includeSummary: !summaryModelSkipped,
        summaryModel: outcomeModel,
      });
    } catch (error) {
      setStartedHere(false);
      toast.error('Could not start the download', { description: error instanceof Error ? error.message : String(error) });
    }
  }, [speechChoice, startBackgroundDownloads, summaryModelSkipped, outcomeModel]);

  const retrySpeech = async () => {
    failures.setSpeech(null);
    try {
      await retryTranscriptEngineDownload();
    } catch (error) {
      failures.setSpeech(categorizeDownloadError(error instanceof Error ? error.message : String(error)));
    }
  };

  const retryOutcome = async () => {
    failures.setOutcome(null);
    try {
      await invoke('builtin_ai_download_model', { modelName: outcomeModel });
    } catch (error) {
      failures.setOutcome(categorizeDownloadError(error instanceof Error ? error.message : String(error)));
    }
  };

  // Finishing saves the choices and reloads into the app; downloads carry on in the core.
  const open = async () => {
    setOpening(true);
    try {
      await completeOnboarding();
      window.location.reload();
    } catch (error) {
      console.error('[Onboarding] Failed to complete:', error);
      toast.error('Could not finish setup', { description: 'Please try again.' });
      setOpening(false);
    }
  };

  const onPress = () => {
    if (button.action === 'start') void start();
    else if (button.action === 'retry') void retrySpeech();
    else if (button.action === 'open') void open();
  };

  const speechOptions: DialogOption[] = ENGINE_OPTIONS.map((option) => ({
    value: engineValue(option),
    label: option.name,
    note: [
      option.provider === recommendedTranscriptProvider && option.model === recommendedTranscriptModel
        ? `Recommended for this ${name}.`
        : '',
      option.description,
      formatMb(option.sizeMb),
    ]
      .filter(Boolean)
      .join(' '),
  }));
  const outcomeOptions: DialogOption[] = SUMMARY_OPTIONS.map((option) => ({
    value: option.model,
    label: option.name,
    note: [
      option.model === recommendedSummaryModel ? `Recommended for this ${name}.` : '',
      option.description,
      formatMb(option.sizeMb),
    ]
      .filter(Boolean)
      .join(' '),
  }));

  const busy = button.action === 'wait' || opening;
  const failure = failures.speech ?? failures.outcome;

  // Desktops can still choose the models; iPhone and iPad take the recommendation (README).
  const canPick = canChoose && !touch;

  return (
    <div className="w-full max-w-[520px] animate-fade">
      <div className={FIRST_RUN_EYEBROW}>Step 2 of 2</div>
      <h1 className="mt-[18px] text-[32px] font-bold leading-[1.05] tracking-[-0.035em] [text-wrap:pretty]">
        {installTitle(phase, device)}
      </h1>
      <p className={`mt-[18px] ${FIRST_RUN_BODY} !text-[18px]`}>{installBody(phase, device, outcomeStatus)}</p>

      <div className="mt-[26px]">
        <div
          role="progressbar"
          aria-label="Model download"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent}
          className="h-[3px] overflow-hidden rounded-full bg-track"
        >
          <div
            className={cn(
              'h-full rounded-full transition-[width] duration-[600ms] ease-out',
              phase === 'failed' ? 'bg-pink' : 'bg-sunset',
            )}
            style={{ width: `${percent}%` }}
          />
        </div>
        <div className="mt-2.5 flex justify-between gap-4 font-mono text-eyebrow uppercase tabular-nums text-dim">
          <span>{installStage(phase)}</span>
          <span>{installSize(phase, parts)}</span>
        </div>
      </div>

      <ul className="mt-2.5">
        <PartRow
          kind="speech"
          part={parts[0]}
          action={canPick && <RowButton onClick={() => setPickSpeech(true)}>Change</RowButton>}
        />
        <PartRow
          kind="outcome"
          part={parts[1]}
          action={
            outcomeStatus === 'failed' ? (
              <RowButton onClick={() => void retryOutcome()}>Try again</RowButton>
            ) : (
              canPick && !summaryModelSkipped && <RowButton onClick={() => setPickOutcome(true)}>Change</RowButton>
            )
          }
        />
      </ul>

      <div className="border-y border-rule">
        {touch ? (
          <SwitchRow
            title={WIFI_ONLY.title}
            description={WIFI_ONLY.note}
            checked={wifiOnly}
            onCheckedChange={setWifiOnly}
          />
        ) : (
          <SwitchRow
            title={`Write outcomes on this ${name}`}
            description={
              summaryModelSkipped
                ? 'Off: only the transcript is written. You can set up a language model later in Settings.'
                : 'Downloads a small language model that writes the summary, decisions and actions.'
            }
            checked={!summaryModelSkipped}
            disabled={!canChoose}
            onCheckedChange={(on) => {
              setSummaryModelSkipped(!on);
              setSelectedSummaryModel(on ? recommendedSummaryModel : '');
            }}
          />
        )}
      </div>

      {failure && (
        <p role="alert" className="mt-4 text-[14px] leading-[1.45] text-pink">
          {failure}
        </p>
      )}

      <p className="mt-4 text-[13px] leading-[1.5] text-dim">{RECORD_MEANWHILE}</p>

      <div className="mt-6">
        <button
          type="button"
          onClick={onPress}
          disabled={busy || (button.action === 'start' && !canStart)}
          aria-busy={busy}
          className={cn(PRIMARY_BUTTON, 'w-full')}
        >
          {busy && (
            <span aria-hidden className="h-3.5 w-3.5 animate-spinner rounded-full border-[2.4px] border-on-sunset border-r-transparent" />
          )}
          <span>{opening ? 'Opening…' : button.label}</span>
        </button>
      </div>

      <OptionDialog
        open={pickSpeech}
        onOpenChange={setPickSpeech}
        title="Speech model"
        description="Turns speech into text on this device. You can change it later in Settings."
        options={speechOptions}
        selected={speechChoice ? [engineValue(speechChoice)] : []}
        onChange={(value) => {
          const picked = parseEngineValue(value);
          if (picked) setSelectedTranscriptProvider(picked.provider, picked.model);
        }}
      />
      <OptionDialog
        open={pickOutcome}
        onOpenChange={setPickOutcome}
        title="Language model"
        description="Writes the summary, decisions and actions on this device. You can change it later in Settings."
        options={outcomeOptions}
        selected={outcomeModel ? [outcomeModel] : []}
        onChange={(value) => {
          setSummaryModelSkipped(false);
          setSelectedSummaryModel(value);
        }}
      />
    </div>
  );
}
