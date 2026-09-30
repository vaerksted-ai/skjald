'use client';

import { useState, useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { formatSummaryModelSizeLabelFromMb } from '@/lib/onboarding-summary-model';
import { builtinStatus, modelRowSpec, type BuiltinStatus, type ModelAction } from './settings/modelRows';
import { ModelRow } from './settings/ModelRow';
import { SettingsRow } from './settings/rows';

interface ModelInfo {
  name: string;
  display_name: string;
  status: BuiltinStatus;
  size_mb: number;
  context_size: number;
  description: string;
  gguf_file: string;
}

interface DownloadProgressInfo {
  downloadedMb: number;
  totalMb: number;
  speedMbps: number;
}

interface DownloadProgressEvent {
  model: string;
  progress: number;
  downloaded_mb?: number;
  total_mb?: number;
  speed_mbps?: number;
  status: string;
}

interface BuiltInModelManagerProps {
  selectedModel: string;
  onModelSelect: (model: string) => void;
}

/** "120.3 of 800.0 MiB · 4.2 MiB/s" */
function progressNote(info: DownloadProgressInfo | undefined): string | undefined {
  if (!info || info.totalMb <= 0) return undefined;
  const speed = info.speedMbps > 0 ? ` · ${info.speedMbps.toFixed(1)} MiB/s` : '';
  return `${info.downloadedMb.toFixed(1)} of ${info.totalMb.toFixed(1)} MiB${speed}`;
}

/**
 * The built-in outcome models (llama.cpp, in the app) as rows of a Settings card: download,
 * cancel, remove, and which one writes outcomes. The recommendation comes from the core, which
 * sizes it to the device's memory (on iPhone and iPad, by RAM). The caller draws the card.
 */
export function BuiltInModelManager({
  selectedModel,
  onModelSelect,
}: BuiltInModelManagerProps) {
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [isLoading, setIsLoading] = useState<boolean>(false);
  const [hasFetched, setHasFetched] = useState<boolean>(false);
  const [downloadProgress, setDownloadProgress] = useState<Record<string, number>>({});
  const [downloadProgressInfo, setDownloadProgressInfo] = useState<Record<string, DownloadProgressInfo>>({});
  const [downloadingModels, setDownloadingModels] = useState<Set<string>>(new Set());
  const [recommendedModelName, setRecommendedModelName] = useState<string | null>(null);

  useEffect(() => {
    invoke<string>('builtin_ai_get_recommended_model')
      .then(setRecommendedModelName)
      .catch((err) => console.error('Failed to fetch recommended built-in AI model:', err));
  }, []);

  const fetchModels = async () => {
    try {
      setIsLoading(true);
      const data = (await invoke('builtin_ai_list_models')) as ModelInfo[];
      setModels(data);

      // Auto-select first available model if none selected
      if (data.length > 0 && !selectedModel) {
        const firstAvailable = data.find((m) => m.status.type === 'available');
        if (firstAvailable) {
          onModelSelect(firstAvailable.name);
        }
      }
    } catch (error) {
      console.error('Failed to fetch built-in AI models:', error);
      toast.error('Failed to load models');
    } finally {
      setIsLoading(false);
      setHasFetched(true);
    }
  };

  useEffect(() => {
    fetchModels();
  }, []);

  // Listen for download progress events
  useEffect(() => {
    let unlisten: (() => void) | undefined;

    const setupListener = async () => {
      unlisten = await listen<DownloadProgressEvent>('builtin-ai-download-progress', (event) => {
        const { model, progress, downloaded_mb, total_mb, speed_mbps, status } = event.payload;

        // Update percentage progress
        setDownloadProgress((prev) => ({
          ...prev,
          [model]: progress,
        }));

        // Update detailed progress info (MB, speed)
        setDownloadProgressInfo((prev) => ({
          ...prev,
          [model]: {
            downloadedMb: downloaded_mb ?? 0,
            totalMb: total_mb ?? 0,
            speedMbps: speed_mbps ?? 0,
          },
        }));

        // Handle downloading status - restore downloadingModels state on modal reopen
        if (status === 'downloading') {
          setDownloadingModels((prev) => {
            if (!prev.has(model)) {
              const newSet = new Set(prev);
              newSet.add(model);
              return newSet;
            }
            return prev;
          });
        }

        // Handle completed status
        if (status === 'completed') {
          setDownloadingModels((prev) => {
            const newSet = new Set(prev);
            newSet.delete(model);
            return newSet;
          });
          // Clean up progress state
          setDownloadProgress((prev) => {
            const { [model]: _, ...rest } = prev;
            return rest;
          });
          setDownloadProgressInfo((prev) => {
            const { [model]: _, ...rest } = prev;
            return rest;
          });
          // Refresh models list
          fetchModels();
          toast.success(`Model ${model} downloaded successfully`);
        }

        // Handle cancelled status
        if (status === 'cancelled') {
          setDownloadingModels((prev) => {
            const newSet = new Set(prev);
            newSet.delete(model);
            return newSet;
          });
          // Clean up progress state
          setDownloadProgress((prev) => {
            const { [model]: _, ...rest } = prev;
            return rest;
          });
          setDownloadProgressInfo((prev) => {
            const { [model]: _, ...rest } = prev;
            return rest;
          });
          // Refresh models list
          fetchModels();
        }

        // Handle error status
        if (status === 'error') {
          setDownloadingModels((prev) => {
            const newSet = new Set(prev);
            newSet.delete(model);
            return newSet;
          });
          // Clean up progress state
          setDownloadProgress((prev) => {
            const { [model]: _, ...rest } = prev;
            return rest;
          });
          setDownloadProgressInfo((prev) => {
            const { [model]: _, ...rest } = prev;
            return rest;
          });

          // Update model status to error locally instead of fetching from backend
          // Backend doesn't persist error status, so fetchModels() would return not_downloaded
          setModels((prevModels) =>
            prevModels.map((m) =>
              m.name === model
                ? {
                    ...m,
                    status: { type: 'error', progress: 0 },
                  }
                : m
            )
          );

          // Don't show error toast here - DownloadProgressToast already handles it
          // Don't call fetchModels() - it would overwrite error status with not_downloaded
        }
      });
    };

    setupListener();

    return () => {
      if (unlisten) {
        unlisten();
      }
    };
  }, []);

  const downloadModel = async (modelName: string) => {
    try {
      // Optimistically add to downloadingModels for immediate UI feedback
      setDownloadingModels((prev) => new Set([...prev, modelName]));

      await invoke('builtin_ai_download_model', { modelName });
    } catch (error) {
      console.error('Failed to download model:', error);

      // Check if this is a cancellation error (starts with "CANCELLED:")
      const errorMsg = String(error);
      if (errorMsg.startsWith('CANCELLED:')) {
        // Cancel handler already removed from downloadingModels
        // Don't show error toast for cancellations - cancel function already shows info toast
        return;
      }

      // For real errors, show toast and remove from downloading
      toast.error(`Failed to download ${modelName}`);

      setDownloadingModels((prev) => {
        const newSet = new Set(prev);
        newSet.delete(modelName);
        return newSet;
      });

      // Refresh model list to get updated Error status from backend
      fetchModels();
    }
  };

  const cancelDownload = async (modelName: string) => {
    try {
      await invoke('builtin_ai_cancel_download', { modelName });
      toast.info(`Download of ${modelName} cancelled`);
      setDownloadingModels((prev) => {
        const newSet = new Set(prev);
        newSet.delete(modelName);
        return newSet;
      });
    } catch (error) {
      console.error('Failed to cancel download:', error);
    }
  };

  const deleteModel = async (modelName: string) => {
    try {
      await invoke('builtin_ai_delete_model', { modelName });
      toast.success(`Model ${modelName} deleted`);
      fetchModels();
    } catch (error) {
      console.error('Failed to delete model:', error);
      toast.error(`Failed to delete ${modelName}`);
    }
  };

  // Don't show loading spinner if we have downloads in progress - show the model list instead
  if (isLoading && downloadingModels.size === 0) {
    return <SettingsRow description="Loading models…" />;
  }

  // Only show "no models" message after fetch has completed
  if (hasFetched && models.length === 0) {
    return <SettingsRow description="No models found. Download a model to get started with Built-in AI." />;
  }

  const handleAction = (model: ModelInfo, action: ModelAction) => {
    switch (action) {
      case 'use':
        onModelSelect(model.name);
        break;
      case 'remove':
        deleteModel(model.name);
        break;
      case 'download':
      case 'retry':
      case 'redownload':
        downloadModel(model.name);
        break;
      case 'cancel':
        cancelDownload(model.name);
        break;
    }
  };

  // The recommended model first, then the rest as the core lists them.
  const ordered = [
    ...models.filter((model) => model.name === recommendedModelName),
    ...models.filter((model) => model.name !== recommendedModelName),
  ];

  return (
    <>
      {ordered.map((model) => (
        <ModelRow
          key={model.name}
          title={model.display_name || model.name}
          spec={modelRowSpec({
            status: builtinStatus(
              downloadingModels.has(model.name) ? { type: 'downloading' } : model.status,
              downloadProgress[model.name],
            ),
            inUse: selectedModel === model.name,
            sizeLabel: formatSummaryModelSizeLabelFromMb(model.size_mb),
            detail: [model.description, `${model.context_size} tokens`].filter(Boolean).join(', '),
            recommended: model.name === recommendedModelName,
            progressNote: progressNote(downloadProgressInfo[model.name]),
          })}
          onAction={(action) => handleAction(model, action)}
        />
      ))}
    </>
  );
}
