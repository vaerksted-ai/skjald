import React, { useState, useEffect, useCallback, useMemo, useRef } from 'react';
import {
  Download,
  Loader2,
  AlertCircle,
  CheckCircle2,
  X,
  FileAudio,
  ChevronDown,
  ChevronUp,
} from 'lucide-react';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../ui/dialog';
import { Button } from '../ui/button';
import { Input } from '../ui/input';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '../ui/select';
import { toast } from 'sonner';
import { useConfig } from '@/contexts/ConfigContext';
import { useImportAudio, ImportResult } from '@/hooks/useImportAudio';
import { useRouter } from 'next/navigation';
import { useSidebar } from '../Sidebar/SidebarProvider';
import { LANGUAGES } from '@/constants/languages';
import { useTranscriptionModels, ModelOption } from '@/hooks/useTranscriptionModels';
import { deviceWordNow } from '@/hooks/usePlatform';
import { getAudioFormatsDotList, isTranscriptFormat } from '@/constants/audioFormats';
import { importDateForCore, todayLocalISO } from '@/lib/importDate';


interface ImportAudioDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  preselectedFile?: string | null;
  onComplete?: () => void;
}

function formatDuration(seconds: number): string {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const secs = Math.floor(seconds % 60);

  if (hours > 0) {
    return `${hours}:${minutes.toString().padStart(2, '0')}:${secs.toString().padStart(2, '0')}`;
  }
  return `${minutes}:${secs.toString().padStart(2, '0')}`;
}

/** The core's raw stage keys, said the way the design handoff says them. */
const STAGE_LABELS: Record<string, string> = {
  copying: 'Copying the file',
  decoding: 'Decoding audio',
  resampling: 'Decoding audio',
  vad: 'Transcribing on device',
  transcribing: 'Transcribing on device',
  saving: 'Saving the session',
};

const EYEBROW = 'font-mono text-eyebrow uppercase text-ink-muted';

function formatFileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

export function ImportAudioDialog({
  open,
  onOpenChange,
  preselectedFile,
  onComplete,
}: ImportAudioDialogProps) {
  const router = useRouter();
  const { refetchMeetings } = useSidebar();
  const { selectedLanguage, transcriptModelConfig } = useConfig();

  const [title, setTitle] = useState('');
  const [date, setDate] = useState(todayLocalISO);
  const [selectedLang, setSelectedLang] = useState(selectedLanguage || 'auto');
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [titleModifiedByUser, setTitleModifiedByUser] = useState(false);

  // Always start as false — represents "dialog has not yet been opened".
  // Do NOT initialize from the `open` prop: if the component mounts with open=true
  // (e.g. drag-drop path), we still need the initialization effect to run.
  const prevOpenRef = useRef(false);

  // Use centralized model fetching hook
  const {
    availableModels,
    selectedModelKey,
    setSelectedModelKey,
    loadingModels,
    fetchModels,
    resetSelection,
  } = useTranscriptionModels(transcriptModelConfig);

  const handleImportComplete = useCallback((result: ImportResult) => {
    toast.success(`Import complete. ${result.segments_count} segments created.`);

    // Refresh the list, then on to Processing, which writes the outcome (Settings > auto-summary on Mac)
    refetchMeetings();
    onComplete?.();
    onOpenChange(false);
    router.push(`/processing?id=${encodeURIComponent(result.meeting_id)}`);
  }, [router, refetchMeetings, onComplete, onOpenChange]);

  const handleImportError = useCallback((error: string) => {
    toast.error('Import failed', { description: error });
  }, []);

  const {
    status,
    fileInfo,
    progress,
    error,
    isProcessing,
    isBusy,
    selectFile,
    validateFile,
    startImport,
    cancelImport,
    reset,
  } = useImportAudio({
    onComplete: handleImportComplete,
    onError: handleImportError,
  });

  // Reset state only when dialog transitions from closed to open
  // This prevents re-initialization when config changes while dialog is already open (Bug #4 & #5)
  useEffect(() => {
    const wasOpen = prevOpenRef.current;
    prevOpenRef.current = open;

    // Only initialize when transitioning from closed (false) to open (true)
    if (open && !wasOpen) {
      reset();
      resetSelection();
      setTitle('');
      setTitleModifiedByUser(false);
      setSelectedLang(selectedLanguage || 'auto');
      setShowAdvanced(false);

      // Validate preselected file if provided
      if (preselectedFile) {
        validateFile(preselectedFile).then((info) => {
          if (info) {
            setTitle(info.filename);
          }
        });
      }

      // Fetch available models using centralized hook
      fetchModels();
    }
  }, [open, preselectedFile, selectedLanguage, transcriptModelConfig, reset, resetSelection, validateFile, fetchModels]);

  // Update title when fileInfo changes
  useEffect(() => {
    if (fileInfo && !title && !titleModifiedByUser) {
      setTitle(fileInfo.filename);
    }
  }, [fileInfo, title, titleModifiedByUser]);

  const selectedModel = useMemo((): ModelOption | undefined => {
    if (!selectedModelKey) return undefined;
    const colonIndex = selectedModelKey.indexOf(':');
    if (colonIndex === -1) return undefined;
    const provider = selectedModelKey.slice(0, colonIndex);
    const name = selectedModelKey.slice(colonIndex + 1);
    return availableModels.find((m) => m.provider === provider && m.name === name);
  }, [selectedModelKey, availableModels]);
  const isParakeetModel = selectedModel?.provider === 'parakeet';

  useEffect(() => {
    if (isParakeetModel && selectedLang !== 'auto') {
      setSelectedLang('auto');
    }
  }, [isParakeetModel, selectedLang]);

  const handleSelectFile = async () => {
    const info = await selectFile();
    if (info) {
      setTitle(info.filename);
    }
  };

  const handleStartImport = async () => {
    if (!fileInfo) return;

    await startImport(
      fileInfo.path,
      title || fileInfo.filename,
      isParakeetModel ? null : selectedLang === 'auto' ? null : selectedLang,
      selectedModel?.name || null,
      selectedModel?.provider || null,
      null,
      importDateForCore(date)
    );
  };

  const handleCancel = async () => {
    if (isProcessing) {
      await cancelImport();
      toast.info('Import cancelled');
    }
    onOpenChange(false);
  };

  // Prevent closing during processing
  const handleOpenChange = (newOpen: boolean) => {
    if (!newOpen && isProcessing) {
      return;
    }
    onOpenChange(newOpen);
  };

  const handleEscapeKeyDown = (event: KeyboardEvent) => {
    if (isProcessing) {
      event.preventDefault();
    }
  };

  const handleInteractOutside = (event: Event) => {
    if (isProcessing) {
      event.preventDefault();
    }
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent
        className="max-w-[520px] rounded-sheet"
        onEscapeKeyDown={handleEscapeKeyDown}
        onInteractOutside={handleInteractOutside}
      >
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2.5 text-[19px]">
            <span
              className={`flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-lg ${
                error ? 'bg-signal/10 text-signal' : 'bg-ink text-paper'
              }`}
            >
              {isProcessing ? (
                <Loader2 aria-hidden className="h-3.5 w-3.5 animate-spin" strokeWidth={2} />
              ) : error ? (
                <AlertCircle aria-hidden className="h-3.5 w-3.5" strokeWidth={2} />
              ) : status === 'complete' ? (
                <CheckCircle2 aria-hidden className="h-3.5 w-3.5" strokeWidth={2} />
              ) : (
                <Download aria-hidden className="h-3.5 w-3.5" strokeWidth={2} />
              )}
            </span>
            {isProcessing ? 'Importing audio' : error ? 'Import failed' : status === 'complete' ? 'Import complete' : 'Import a recording or transcript'}
          </DialogTitle>
          <DialogDescription className="text-pretty">
            {isProcessing
              ? `Transcribing on this ${deviceWordNow()}. You can keep working; this window can be cancelled.`
              : error
              ? 'An error occurred during import'
              : 'Turn a recording you already have into a session with a transcript and an outcome.'}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4 py-4">
          {/* File selection / info */}
          {!isProcessing && !error && (
            <>
              {fileInfo ? (
                <div className="space-y-1 rounded-card border-[0.5px] border-ink/[0.14] bg-surface/70 p-4">
                  <div className="flex items-start gap-3">
                    <span className="flex h-[34px] w-[34px] shrink-0 items-center justify-center rounded-icon bg-accent-soft text-accent">
                      <FileAudio aria-hidden className="h-[17px] w-[17px]" strokeWidth={1.8} />
                    </span>
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-[14.5px] font-semibold text-ink">{fileInfo.filename}</p>
                      <p className="mt-1 font-mono text-meta uppercase text-ink-muted">
                        {[formatDuration(fileInfo.duration_seconds), formatFileSize(fileInfo.size_bytes), fileInfo.format].join(' · ')}
                      </p>
                    </div>
                    <Button variant="outline" size="sm" onClick={handleSelectFile} className="shrink-0">
                      Change
                    </Button>
                  </div>

                  {/* Editable title */}
                  <div className="space-y-1.5 pt-3">
                    <label htmlFor="import-title" className={EYEBROW}>Meeting title</label>
                    <Input
                      id="import-title"
                      value={title}
                      onChange={(e) => {
                        setTitle(e.target.value);
                        setTitleModifiedByUser(true);
                      }}
                      placeholder="Name this meeting"
                      className="h-11 rounded-[11px] border-[0.5px] border-ink/[0.16] bg-paper/80 text-[14.5px] shadow-none"
                    />
                  </div>

                  {/* The day it took place */}
                  <div className="space-y-1.5 pt-3">
                    <label htmlFor="import-date" className={EYEBROW}>Date</label>
                    <Input
                      id="import-date"
                      type="date"
                      value={date}
                      max={todayLocalISO()}
                      onChange={(e) => setDate(e.target.value || todayLocalISO())}
                      className="h-11 rounded-[11px] border-[0.5px] border-ink/[0.16] bg-paper/80 text-[14.5px] shadow-none"
                    />
                  </div>
                </div>
              ) : (
                <div className="rounded-card border-[1.5px] border-dashed border-line-strong bg-paper/50 px-5 py-8 text-center">
                  <FileAudio aria-hidden className="mx-auto h-10 w-10 text-ink-muted" strokeWidth={1.4} />
                  <Button onClick={handleSelectFile} disabled={status === 'validating'} className="mt-3.5">
                    {status === 'validating' ? (
                      <>
                        <Loader2 className="h-4 w-4 animate-spin" />
                        Validating...
                      </>
                    ) : (
                      <>
                        <Download className="h-4 w-4" />
                        Select a recording or transcript
                      </>
                    )}
                  </Button>
                  <p className="mt-3 font-mono text-[12px] uppercase tracking-[0.08em] text-ink-muted">
                    {getAudioFormatsDotList()}
                  </p>
                </div>
              )}

              {/* Advanced options (collapsible) */}
              {fileInfo && !isTranscriptFormat(fileInfo.format) && (
                <div className="overflow-hidden rounded-card border-[0.5px] border-ink/[0.14] bg-paper/50">
                  <button
                    type="button"
                    onClick={() => setShowAdvanced(!showAdvanced)}
                    aria-expanded={showAdvanced}
                    className="flex min-h-11 w-full items-center justify-between px-4 py-2 text-[13.5px] font-semibold text-ink-secondary transition-colors hover:bg-surface/80"
                  >
                    <span>Advanced options</span>
                    {showAdvanced ? (
                      <ChevronUp aria-hidden className="h-4 w-4" />
                    ) : (
                      <ChevronDown aria-hidden className="h-4 w-4" />
                    )}
                  </button>

                  {showAdvanced && (
                    <div className="space-y-4 border-t border-hairline px-4 pb-4 pt-3.5">
                      {/* Model selector */}
                      {availableModels.length > 0 && (
                        <div className="space-y-2">
                          <span className={EYEBROW}>Model</span>
                          <Select
                            value={selectedModelKey}
                            onValueChange={setSelectedModelKey}
                            disabled={loadingModels}
                          >
                            <SelectTrigger className="h-11 w-full rounded-[11px]">
                              <SelectValue placeholder={loadingModels ? 'Loading models...' : 'Select model'} />
                            </SelectTrigger>
                            <SelectContent>
                              {availableModels.map((model) => (
                                <SelectItem
                                  key={`${model.provider}:${model.name}`}
                                  value={`${model.provider}:${model.name}`}
                                >
                                  {model.displayName} ({Math.round(model.size_mb)} MB)
                                </SelectItem>
                              ))}
                            </SelectContent>
                          </Select>
                        </div>
                      )}

                      {/* Language selector */}
                      <div className="space-y-2">
                        <span className={EYEBROW}>Language</span>
                        {!isParakeetModel ? (
                          <Select value={selectedLang} onValueChange={setSelectedLang}>
                            <SelectTrigger className="h-11 w-full rounded-[11px]">
                              <SelectValue placeholder="Select language" />
                            </SelectTrigger>
                            <SelectContent className="max-h-60">
                              {LANGUAGES.map((lang) => (
                                <SelectItem key={lang.code} value={lang.code}>
                                  {lang.name}
                                </SelectItem>
                              ))}
                            </SelectContent>
                          </Select>
                        ) : (
                          <p className="text-pretty text-[12.5px] leading-[1.45] text-ink-secondary">
                            Language selection isn't supported for Parakeet. It always detects automatically.
                          </p>
                        )}
                      </div>
                    </div>
                  )}
                </div>
              )}
            </>
          )}

          {/* Progress display */}
          {isProcessing && progress && (
            <div>
              <div
                role="progressbar"
                aria-label="Import progress"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={Math.round(Math.min(progress.progress_percentage, 100))}
                className="h-2.5 w-full overflow-hidden rounded-full bg-hairline"
              >
                <div
                  className="h-full rounded-full bg-accent transition-[width] duration-[400ms] ease-out"
                  style={{ width: `${Math.min(progress.progress_percentage, 100)}%` }}
                />
              </div>
              <div className="mt-2 flex items-baseline justify-between font-mono text-eyebrow uppercase tracking-[0.08em] text-ink-muted">
                <span>{STAGE_LABELS[progress.stage] ?? progress.stage}</span>
                <span>{Math.round(progress.progress_percentage)}%</span>
              </div>
              <p className="mt-3.5 text-pretty font-serif text-[17px] leading-normal text-ink-secondary">{progress.message}</p>
            </div>
          )}

          {/* Error display */}
          {error && (
            <div role="alert" className="rounded-[13px] border border-signal/[0.28] bg-signal/5 px-3.5 py-3">
              <p className="text-[13.5px] leading-[1.45] text-ink">{error}</p>
            </div>
          )}
        </div>

        <DialogFooter>
          {!isProcessing && !error && (
            <>
              <Button variant="outline" onClick={() => onOpenChange(false)}>
                Cancel
              </Button>
              <Button onClick={handleStartImport} disabled={!fileInfo}>
                {fileInfo ? (isTranscriptFormat(fileInfo.format) ? 'Import transcript' : 'Import and transcribe') : 'Choose a file first'}
              </Button>
            </>
          )}
          {isProcessing && (
            <Button variant="outline" onClick={handleCancel}>
              <X aria-hidden className="h-4 w-4" />
              Cancel import
            </Button>
          )}
          {error && (
            <>
              <Button variant="outline" onClick={() => onOpenChange(false)}>
                Close
              </Button>
              <Button onClick={reset} variant="outline">
                Try Again
              </Button>
            </>
          )}
        </DialogFooter>
        {!error && (
          <p className="border-t border-hairline pt-3 text-[12.5px] leading-[1.45] text-ink-secondary">
            Transcription runs on this {deviceWordNow()}. The file is read where it sits — nothing is uploaded.
          </p>
        )}
      </DialogContent>
    </Dialog>
  );
}
