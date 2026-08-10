'use client';

import { useState, useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { motion } from 'framer-motion';
import { Button } from '@/components/ui/button';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Progress } from '@/components/ui/progress';
import { cn } from '@/lib/utils';
import { RefreshCw, BadgeAlert, Trash2 } from 'lucide-react';
import { toast } from 'sonner';
import { formatSummaryModelSizeLabelFromMb } from '@/lib/onboarding-summary-model';
import { Accordion, AccordionContent, AccordionItem, AccordionTrigger } from '@/components/ui/accordion';

interface ModelInfo {
  name: string;
  display_name: string;
  status: {
    type: 'not_downloaded' | 'downloading' | 'available' | 'corrupted' | 'error';
    progress?: number;
  };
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

interface BuiltInModelManagerProps {
  selectedModel: string;
  onModelSelect: (model: string) => void;
  layout?: 'inline' | 'dialog';
}

export function BuiltInModelManager({
  selectedModel,
  onModelSelect,
  layout = 'inline',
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
      unlisten = await listen('builtin-ai-download-progress', (event: any) => {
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
                    status: {
                      type: 'error',
                      progress: 0,
                    } as any,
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
    return (
      <div className="text-center py-8 text-muted-foreground">
        <RefreshCw className="mx-auto h-8 w-8 animate-spin mb-2" />
        Loading models...
      </div>
    );
  }

  // Only show "no models" message after fetch has completed
  if (hasFetched && models.length === 0) {
    return (
      <Alert>
        <AlertDescription>
          No models found. Download a model to get started with Built-in AI.
        </AlertDescription>
      </Alert>
    );
  }

  const primaryModels = models.filter((model) => model.name === recommendedModelName);
  const advancedModels = models.filter((model) => model.name !== recommendedModelName);

  const renderModel = (model: ModelInfo, isRecommended: boolean) => {
    const progress = downloadProgress[model.name];
    const progressInfo = downloadProgressInfo[model.name];
    const modelIsDownloading = downloadingModels.has(model.name);
    const isAvailable = model.status.type === 'available';
    const isNotDownloaded = model.status.type === 'not_downloaded';
    const isCorrupted = model.status.type === 'corrupted';
    const isError = model.status.type === 'error';
    const isSelected = selectedModel === model.name;

    return (
      <motion.div
        key={model.name}
        initial={{ opacity: 0, y: 5 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.2 }}
        className={cn(
          'group px-4 py-3 transition-colors',
          isSelected && isAvailable
            ? 'bg-background'
            : isAvailable && !modelIsDownloading
              ? 'cursor-pointer hover:bg-background/60'
              : ''
        )}
        onClick={() => {
          if (isAvailable && !modelIsDownloading) {
            onModelSelect(model.name);
          }
        }}
      >
        <div className="flex items-center gap-3">
          <span className="text-lg leading-none">🧠</span>

          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <h3 className="text-sm font-medium text-foreground">{model.display_name || model.name}</h3>
              {isRecommended && (
                <span className="shrink-0 rounded bg-blue-100 px-2 py-0.5 text-xs font-medium text-blue-700">
                  Recommended
                </span>
              )}
              {isCorrupted && (
                <span className="flex shrink-0 items-center gap-1 rounded bg-red-100 px-2 py-0.5 text-xs font-medium text-red-700">
                  <BadgeAlert className="h-3 w-3" />
                  Corrupted
                </span>
              )}
              {isError && (
                <span className="shrink-0 rounded bg-red-100 px-2 py-0.5 text-xs font-medium text-red-700">
                  Error
                </span>
              )}
            </div>
            <p className="mt-0.5 truncate text-xs text-muted-foreground">
              {model.description && `${model.description} • `}
              {formatSummaryModelSizeLabelFromMb(model.size_mb)} • {model.context_size} tokens
            </p>
            {(isError || isCorrupted) && (
              <p className="mt-1 text-xs text-red-600">
                {isError && typeof model.status === 'object' && 'Error' in model.status
                  ? (model.status as any).Error
                  : 'File is corrupted. Retry download or delete.'}
              </p>
            )}
          </div>

          <div className="flex flex-shrink-0 items-center gap-2">
            {isSelected && isAvailable && (
              <span className="shrink-0 rounded bg-blue-100 px-2 py-0.5 text-xs font-medium text-blue-700">
                Selected
              </span>
            )}

            {isAvailable && !modelIsDownloading && (
              <button
                onClick={(e) => {
                  e.stopPropagation();
                  deleteModel(model.name);
                }}
                className="p-1 text-muted-foreground opacity-0 transition-opacity hover:text-red-600 group-hover:opacity-100"
                title="Delete model to free up space"
              >
                <Trash2 className="h-4 w-4" />
              </button>
            )}

            {isNotDownloaded && !modelIsDownloading && (
              <Button
                size="sm"
                variant="outline"
                onClick={(e) => {
                  e.stopPropagation();
                  downloadModel(model.name);
                }}
              >
                Download
              </Button>
            )}

            {isError && !modelIsDownloading && (
              <Button
                size="sm"
                variant="outline"
                onClick={(e) => {
                  e.stopPropagation();
                  downloadModel(model.name);
                }}
              >
                Retry
              </Button>
            )}

            {isCorrupted && !modelIsDownloading && (
              <div className="flex gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  onClick={(e) => {
                    e.stopPropagation();
                    deleteModel(model.name);
                  }}
                >
                  Delete
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={(e) => {
                    e.stopPropagation();
                    downloadModel(model.name);
                  }}
                >
                  Re-download
                </Button>
              </div>
            )}
          </div>
        </div>

        {/* Download progress */}
        {modelIsDownloading && progress !== undefined && (
          <div className="mt-2 pl-7">
            <div className="flex items-center gap-2">
              <Progress value={progress} className="h-1.5 flex-1" />
              <span className="w-9 flex-shrink-0 text-right text-xs text-muted-foreground">
                {Math.round(progress)}%
              </span>
              <button
                onClick={(e) => {
                  e.stopPropagation();
                  cancelDownload(model.name);
                }}
                className="flex-shrink-0 text-xs font-medium text-muted-foreground transition-colors hover:text-red-600"
              >
                Cancel
              </button>
            </div>
            {progressInfo?.totalMb > 0 && (
              <p className="mt-1 text-xs text-muted-foreground">
                {progressInfo.downloadedMb.toFixed(1)} MiB / {progressInfo.totalMb.toFixed(1)} MiB
                {progressInfo.speedMbps > 0 && ` (${progressInfo.speedMbps.toFixed(1)} MiB/s)`}
              </p>
            )}
          </div>
        )}
      </motion.div>
    );
  };

  return (
    <div>
      <div className="flex items-center justify-between mb-4">
        <h4 className="text-sm font-bold">Built-in AI Models</h4>
      </div>

      <div
        className={cn(
          'rounded-2xl bg-muted border border-border divide-y divide-border overflow-hidden',
          layout === 'dialog' && 'max-h-[50vh] overflow-y-auto'
        )}
      >
        {primaryModels.map((model) => renderModel(model, true))}

        {advancedModels.length > 0 && (
          <Accordion type="single" collapsible className="w-full" defaultValue="advanced-models">
            <AccordionItem value="advanced-models">
              <AccordionTrigger className="px-4 py-3 text-sm font-medium hover:no-underline">
                Advanced Models
              </AccordionTrigger>
              <AccordionContent className="pb-0">
                <div className="divide-y divide-border border-t border-border">
                  {advancedModels.map((model) => renderModel(model, false))}
                </div>
              </AccordionContent>
            </AccordionItem>
          </Accordion>
        )}
      </div>
    </div>
  );
}
