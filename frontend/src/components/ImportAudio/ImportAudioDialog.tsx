'use client';

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { useConfig } from '@/contexts/ConfigContext';
import { useImportJob } from '@/contexts/ImportJobContext';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '../ui/select';
import { LANGUAGES } from '@/constants/languages';
import { useTranscriptionModels, ModelOption } from '@/hooks/useTranscriptionModels';
import { deviceKindNow, deviceWordNow, useIsIOSPhone } from '@/hooks/usePlatform';
import { SHARE_FOOTER, shareFooterVisible } from '@/lib/openedFile';
import { isTranscriptFormat } from '@/constants/audioFormats';
import { importDateForCore, todayLocalISO } from '@/lib/importDate';
import { stripExtension } from '@/lib/importJob';
import { sessionService } from '@/services/sessionService';
import { useCloudMode } from '@/services/cloudService';
import { IosSheet } from '../ios/IosSheet';
import { PresentationProvider } from '../ios/presentation';

interface ImportAudioDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  preselectedFile?: string | null;
  onComplete?: () => void;
}

const EYEBROW = 'font-mono text-[0.75rem] uppercase tracking-[0.12em] text-dim';

function formatMeta(seconds: number, bytes: number, format: string): string {
  const mb = Math.max(1, Math.round(bytes / (1024 * 1024)));
  const time = isTranscriptFormat(format) ? 'Transcript' : `${Math.max(1, Math.round(seconds / 60))} min`;
  return `${time} · ${mb} MB`;
}

/**
 * Import (design handoff v5 and v5.1): "Bring a recording." as a bottom sheet on the
 * iPhone and a centred card on iPad and Mac. Sources, then the picked file with a title,
 * then "Write it up". Start closes the sheet; the progress row on Home carries on.
 */
export function ImportAudioDialog({ open, onOpenChange, preselectedFile, onComplete }: ImportAudioDialogProps) {
  const cloudMode = useCloudMode();
  const phone = useIsIOSPhone();
  const { selectedLanguage, transcriptModelConfig } = useConfig();
  const { fileInfo, status, error, isProcessing, selectFile, validateFile, reset, begin, clearDone } = useImportJob();

  const [title, setTitle] = useState('');
  const [date, setDate] = useState(todayLocalISO);
  const [tags, setTags] = useState<string[]>([]);
  const [tag, setTag] = useState<string | null>(null);
  const [selectedLang, setSelectedLang] = useState(selectedLanguage || 'auto');
  const [showAdvanced, setShowAdvanced] = useState(false);
  // Always false at mount: "the sheet has not yet been opened" (a drop can mount it open).
  const prevOpenRef = useRef(false);
  const autoPickRef = useRef(false);
  const sawValidatingRef = useRef(false);

  const { availableModels, selectedModelKey, setSelectedModelKey, loadingModels, fetchModels, resetSelection } =
    useTranscriptionModels(transcriptModelConfig);

  // Start fresh only on the closed -> open transition, unless an import is still running.
  useEffect(() => {
    const wasOpen = prevOpenRef.current;
    prevOpenRef.current = open;
    if (!open || wasOpen) return;
    clearDone();
    if (isProcessing) return;
    reset();
    resetSelection();
    setTitle('');
    setTag(null);
    setDate(todayLocalISO());
    setSelectedLang(selectedLanguage || 'auto');
    setShowAdvanced(false);
    sessionService
      .listTags()
      .then((t) => setTags(t.map((x) => x.name)))
      .catch(() => {});
    if (preselectedFile) {
      validateFile(preselectedFile).then((info) => info && setTitle(stripExtension(info.filename)));
    } else {
      // Files is the only source, so there is nothing to choose between: open the picker
      // straight away. Cancelling it closes the sheet again (see the status effect below).
      autoPickRef.current = true;
      sawValidatingRef.current = false;
      pick();
    }
    fetchModels();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  // A file sent while the sheet is already open (Open With, a Dock drop) replaces the one shown.
  const shownFileRef = useRef(preselectedFile);
  useEffect(() => {
    const previous = shownFileRef.current;
    shownFileRef.current = preselectedFile;
    if (!open || isProcessing || !preselectedFile || preselectedFile === previous) return;
    validateFile(preselectedFile).then((info) => info && setTitle(stripExtension(info.filename)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [preselectedFile]);

  const selectedModel = useMemo((): ModelOption | undefined => {
    const i = selectedModelKey?.indexOf(':') ?? -1;
    if (!selectedModelKey || i === -1) return undefined;
    const provider = selectedModelKey.slice(0, i);
    const name = selectedModelKey.slice(i + 1);
    return availableModels.find((m) => m.provider === provider && m.name === name);
  }, [selectedModelKey, availableModels]);
  const parakeet = (selectedModel?.provider ?? transcriptModelConfig.provider) === 'parakeet';

  const pick = useCallback(async () => {
    const info = await selectFile();
    if (info) setTitle(stripExtension(info.filename));
  }, [selectFile]);

  const close = useCallback(() => onOpenChange(false), [onOpenChange]);

  // The picker opened by the sheet itself: a cancel (back to idle with no file and no error)
  // closes the sheet instead of leaving a source list with one entry. An error stays, with its
  // message and the Files row to try again. `validating` must be seen first, because the
  // status is still `idle` in the render that opens the sheet.
  useEffect(() => {
    if (!autoPickRef.current) return;
    if (status === 'validating') {
      sawValidatingRef.current = true;
      return;
    }
    if (!sawValidatingRef.current) return;
    autoPickRef.current = false;
    sawValidatingRef.current = false;
    if (status === 'idle' && !fileInfo) close();
  }, [status, fileInfo, close]);

  const start = async () => {
    if (!fileInfo) return;
    const name = title.trim() || stripExtension(fileInfo.filename);
    const model = selectedModel?.name ?? transcriptModelConfig.model ?? null;
    const provider = selectedModel?.provider ?? transcriptModelConfig.provider ?? null;
    // Closes now; the progress row on Home shows the rest. onComplete first: the layout then
    // knows the file now belongs to the import when the sheet reports closed.
    onComplete?.();
    close();
    await begin(
      fileInfo.path,
      name,
      parakeet || selectedLang === 'auto' ? null : selectedLang,
      model,
      provider,
      tag,
      importDateForCore(date),
    );
  };

  const isText = isTranscriptFormat(fileInfo?.format);
  const picked = !!fileInfo && !isProcessing;

  const body = (
    <div className={phone ? 'px-2' : ''}>
      {isProcessing ? (
        <>
          <h2 className="text-[1.75rem] font-bold leading-[1.1] tracking-[-0.03em] text-fg">One at a time.</h2>
          <p className="mt-2.5 font-serif text-[1.0625rem] leading-[1.5] text-muted [text-wrap:pretty]">
            An import is still running. Its progress is at the top of Home.
          </p>
          <button
            type="button"
            onClick={close}
            className="mt-6 h-12 w-full rounded-full border-[0.5px] border-border text-[0.9375rem] font-medium text-fg"
          >
            Close
          </button>
        </>
      ) : !picked ? (
        <>
          <h2 className="text-[1.75rem] font-bold leading-[1.1] tracking-[-0.03em] text-fg">Bring a recording.</h2>
          <p className="mt-2.5 font-serif text-[1.0625rem] leading-[1.5] text-muted [text-wrap:pretty]">
            {cloudMode
              ? `It is sent to Skjald Cloud to be written up, and deleted from there once it is transcribed.`
              : `It is read here on the ${deviceWordNow()} and never uploaded.`}
          </p>
          {error && <p role="alert" className="mt-3 text-[0.9062rem] leading-normal text-signal">{error}</p>}
          <div className="mt-6 flex flex-col">
            <button
              type="button"
              onClick={pick}
              disabled={status === 'validating'}
              className="flex min-h-11 w-full items-center gap-3.5 border-t border-rule py-4 text-left text-fg transition-colors hover:text-cyan disabled:opacity-60"
            >
              <span className="flex-1">
                <span className="block text-[1rem] font-semibold">Files</span>
                <span className="mt-0.5 block text-[0.8125rem] text-muted">Audio, video or a transcript</span>
              </span>
              <ChevronRight aria-hidden className="h-3.5 w-3.5 text-dim" strokeWidth={2} />
            </button>
          </div>
          {shareFooterVisible(deviceKindNow()) && (
            <p className="mt-1 border-t border-rule pt-4 text-[0.8125rem] leading-[1.45] text-dim">{SHARE_FOOTER}</p>
          )}
        </>
      ) : (
        <div className="animate-fade">
          <p className={`${EYEBROW} !text-cyan`}>Files</p>
          <h2 className="mt-2.5 truncate text-[1.75rem] font-bold leading-[1.1] tracking-[-0.03em] text-fg">
            {fileInfo.filename}
          </h2>
          <p className="mt-1.5 font-mono text-[0.75rem] text-dim">
            {formatMeta(fileInfo.duration_seconds, fileInfo.size_bytes, fileInfo.format)}
          </p>
          <div className="glass mt-[26px] flex h-[50px] items-center !rounded-[14px] px-4">
            <input
              type="text"
              aria-label="Title"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder="What was this meeting?"
              className="min-w-0 flex-1 bg-transparent text-[1rem] text-fg outline-none placeholder:text-dim"
            />
          </div>
          <div className="mt-3 flex items-center gap-3">
            <label htmlFor="import-date" className={EYEBROW}>
              Date
            </label>
            <input
              id="import-date"
              type="date"
              aria-label="Date of the meeting"
              value={date}
              max={todayLocalISO()}
              onChange={(e) => setDate(e.target.value || todayLocalISO())}
              className="glass min-h-11 flex-1 !rounded-[14px] px-3.5 text-[1rem] text-fg"
            />
          </div>
          {tags.length > 0 && (
            <div className="mt-3 flex flex-wrap gap-2">
              {tags.map((t) => {
                const on = tag?.toLowerCase() === t.toLowerCase();
                return (
                  <button
                    key={t}
                    type="button"
                    aria-pressed={on}
                    onClick={() => setTag(on ? null : t)}
                    className={`min-h-11 rounded-full border-[1.5px] px-3.5 py-2 text-[0.875rem] font-semibold ${
                      on ? 'border-pink bg-pink/15 text-pink' : 'border-border text-lede'
                    }`}
                  >
                    {t}
                  </button>
                );
              })}
            </div>
          )}
          {!phone && !isText && (
            <div className="mt-3">
              <button
                type="button"
                onClick={() => setShowAdvanced((v) => !v)}
                aria-expanded={showAdvanced}
                className="flex min-h-11 items-center gap-1.5 text-[0.875rem] font-semibold text-muted hover:text-fg"
              >
                Advanced options
                <ChevronDown
                  aria-hidden
                  className={`h-3.5 w-3.5 transition-transform motion-reduce:transition-none ${showAdvanced ? 'rotate-180' : ''}`}
                />
              </button>
              {showAdvanced && (
                <div className="space-y-3.5 pb-1 pt-1.5">
                  {availableModels.length > 0 && (
                    <div className="space-y-2">
                      <span className={EYEBROW}>Model</span>
                      <Select value={selectedModelKey} onValueChange={setSelectedModelKey} disabled={loadingModels}>
                        <SelectTrigger className="h-11 w-full rounded-[11px]">
                          <SelectValue placeholder={loadingModels ? 'Loading models...' : 'Select model'} />
                        </SelectTrigger>
                        <SelectContent>
                          {availableModels.map((m) => (
                            <SelectItem key={`${m.provider}:${m.name}`} value={`${m.provider}:${m.name}`}>
                              {m.displayName} ({Math.round(m.size_mb)} MB)
                            </SelectItem>
                          ))}
                        </SelectContent>
                      </Select>
                    </div>
                  )}
                  <div className="space-y-2">
                    <span className={EYEBROW}>Language</span>
                    {!parakeet ? (
                      <Select value={selectedLang} onValueChange={setSelectedLang}>
                        <SelectTrigger className="h-11 w-full rounded-[11px]">
                          <SelectValue placeholder="Select language" />
                        </SelectTrigger>
                        <SelectContent className="max-h-60">
                          {LANGUAGES.map((l) => (
                            <SelectItem key={l.code} value={l.code}>
                              {l.name}
                            </SelectItem>
                          ))}
                        </SelectContent>
                      </Select>
                    ) : (
                      <p className="text-[0.8125rem] leading-[1.45] text-muted">
                        Parakeet always detects the language automatically.
                      </p>
                    )}
                  </div>
                </div>
              )}
            </div>
          )}
          <button
            type="button"
            onClick={start}
            className="press mt-4 h-14 w-full rounded-full bg-sunset-deep text-[1rem] font-semibold text-on-sunset shadow-[0_12px_30px_rgba(255,79,163,0.3)] active:scale-[0.98]"
          >
            {isText ? 'Import transcript' : 'Write it up'}
          </button>
          <button
            type="button"
            onClick={pick}
            className="mt-1.5 h-11 w-full text-[0.9375rem] font-medium text-muted hover:text-fg"
          >
            Pick another
          </button>
        </div>
      )}
    </div>
  );

  // The layout mounts this outside the shells, so it brings its own layer and presentation.
  return (
    <PresentationProvider value={phone ? 'sheet' : 'dialog'}>
      <div className="pointer-events-none fixed inset-0 z-[70] [&>*]:pointer-events-auto">
        <IosSheet open={open} onClose={close} label="Bring a recording" width={460}>
          {body}
        </IosSheet>
      </div>
    </PresentationProvider>
  );
}
