'use client';

import React, { useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { MoreHorizontal } from 'lucide-react';
import { toast } from 'sonner';
import { useConfig } from '@/contexts/ConfigContext';
import { deviceKindNow } from '@/hooks/usePlatform';
import { useTranscriptionModels } from '@/hooks/useTranscriptionModels';
import { useTranscriptLanguagePreferences } from '@/hooks/useTranscriptLanguagePreferences';
import { useSummaryLanguage } from '@/hooks/meeting-details/useSummaryLanguage';
import { WHISPER_LANGUAGES, sortLanguagesWithPriority } from '@/components/LanguageSelection';
import { AUTO_VALUE, LANGUAGE_OPTIONS } from '@/lib/summary-languages';
import { IosSheet } from '@/components/ios/IosSheet';
import { deskEyebrow } from './deskUi';

const row =
  'flex w-full items-center gap-2.5 rounded-[10px] px-2.5 py-[9px] text-left hover:bg-surface/90 disabled:opacity-50 disabled:hover:bg-transparent';
const select =
  'h-9 w-full rounded-[10px] border-[0.5px] border-ink/[0.16] bg-lift/70 px-2.5 text-[13.5px] text-ink outline-none';

/**
 * Session › More (iPad/Mac): the pre-v2 meeting page's tools, kept in the v2
 * layout - write the outcome again, its language, transcribe again, separate
 * speakers again, and open the session's folder. Its button sits at the foot of
 * the Details panel, so the menu opens upward.
 */
export function DeskSessionMore({
  meetingId,
  folderPath,
  open,
  onOpenChange,
  onWriteAgain,
  onTranscribeAgain,
  onSeparateAgain,
  busy,
}: {
  meetingId: string;
  folderPath: string | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onWriteAgain: () => void;
  onTranscribeAgain: () => void;
  onSeparateAgain: () => void;
  /** Something is already running on this session (writing, transcribing, separating). */
  busy: boolean;
}) {
  const root = useRef<HTMLDivElement>(null);
  const { summaryLang, handleLangChange } = useSummaryLanguage({ meetingId });
  const [folderLabel, setFolderLabel] = useState<string | null>(null);
  useEffect(() => {
    const kind = deviceKindNow();
    // iPad has no Finder to open a folder in.
    setFolderLabel(kind === 'mac' ? 'Show in Finder' : kind === 'ipad' ? null : 'Open the folder');
  }, []);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (root.current && !root.current.contains(e.target as Node)) onOpenChange(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onOpenChange(false);
    };
    window.addEventListener('mousedown', onDown);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown);
      window.removeEventListener('keydown', onKey);
    };
  }, [open, onOpenChange]);

  const act = (fn: () => void) => () => {
    onOpenChange(false);
    fn();
  };

  return (
    <div ref={root} className="relative">
      <button
        type="button"
        onClick={() => onOpenChange(!open)}
        aria-label="More"
        aria-expanded={open}
        className={`relative flex h-9 w-9 items-center justify-center rounded-[11px] border-[0.5px] border-ink/[0.18] text-ink shadow-[inset_0_1px_0_rgba(255,255,255,0.9)] after:absolute after:-inset-1 after:content-[''] hover:bg-surface/90 ${
          open ? 'bg-surface/95' : 'bg-lift/60'
        }`}
      >
        <MoreHorizontal className="h-[15px] w-[15px]" strokeWidth={1.9} />
      </button>
      {open && (
        <div className="absolute bottom-11 right-0 z-50 w-[298px] animate-rise rounded-card border-[0.5px] border-ink/[0.16] bg-paper/[0.96] p-2 shadow-[0_20px_50px_rgba(14,13,28,0.18)] backdrop-blur-[30px] backdrop-saturate-[1.8] motion-reduce:animate-none">
          <div className={`${deskEyebrow} px-2.5 pb-1.5 pt-2`}>Outcome</div>
          <div className="px-2.5 pb-2">
            <label className="mb-1 block text-[12px] text-ink-secondary" htmlFor="desk-summary-language">
              Written in
            </label>
            <select
              id="desk-summary-language"
              value={summaryLang ?? AUTO_VALUE}
              onChange={(e) => handleLangChange(e.target.value === AUTO_VALUE ? null : e.target.value)}
              className={select}
            >
              <option value={AUTO_VALUE}>Auto — the transcript&apos;s language</option>
              {LANGUAGE_OPTIONS.map((o) => (
                <option key={o.code} value={o.code}>
                  {o.label}
                </option>
              ))}
            </select>
          </div>
          <button type="button" disabled={busy} onClick={act(onWriteAgain)} className={row}>
            <span className="flex-1">
              <span className="block text-[14px] font-semibold text-ink">Write the outcome again</span>
              <span className="mt-px block text-[12px] leading-[1.4] text-ink-secondary">
                From the transcript as it is now, with your corrections.
              </span>
            </span>
          </button>

          <div className={`${deskEyebrow} mt-1.5 border-t border-hairline px-2.5 pb-1.5 pt-3`}>Transcript</div>
          <button type="button" disabled={busy || !folderPath} onClick={act(onTranscribeAgain)} className={row}>
            <span className="flex-1">
              <span className="block text-[14px] font-semibold text-ink">Transcribe again…</span>
              <span className="mt-px block text-[12px] leading-[1.4] text-ink-secondary">
                From the recording, with another model or language. Replaces the lines.
              </span>
            </span>
          </button>
          <button type="button" disabled={busy || !folderPath} onClick={act(onSeparateAgain)} className={row}>
            <span className="flex-1">
              <span className="block text-[14px] font-semibold text-ink">Separate speakers again</span>
              <span className="mt-px block text-[12px] leading-[1.4] text-ink-secondary">
                Who said what, worked out again from the recording.
              </span>
            </span>
          </button>
          {folderLabel && folderPath && (
            <button
              type="button"
              onClick={act(() => {
                invoke('open_meeting_folder', { meetingId }).catch((e) =>
                  toast.error('The folder could not be opened', { description: String(e) }),
                );
              })}
              className={`${row} mt-1.5 border-t border-hairline`}
            >
              <span className="flex-1 text-[14px] font-semibold text-ink">{folderLabel}</span>
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/**
 * Transcribe again (iPad/Mac dialog): model and language for a new pass over
 * the recording. The pass runs in the background; the session shows progress.
 */
export function DeskTranscribeAgainDialog({
  open,
  onClose,
  onStart,
}: {
  open: boolean;
  onClose: () => void;
  onStart: (opts: { language: string | null; model: string | null; provider: string | null }) => Promise<boolean>;
}) {
  const { selectedLanguage, transcriptModelConfig } = useConfig();
  const { default_language: defaultLanguage, quick_select_languages: quickSelect } = useTranscriptLanguagePreferences();
  const { availableModels, selectedModelKey, setSelectedModelKey, loadingModels, fetchModels, resetSelection } =
    useTranscriptionModels(transcriptModelConfig);
  const [language, setLanguage] = useState(selectedLanguage ?? 'auto');

  useEffect(() => {
    if (!open) return;
    resetSelection();
    setLanguage(selectedLanguage ?? 'auto');
    fetchModels();
    // Only on opening.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  const model = useMemo(() => {
    const at = selectedModelKey.indexOf(':');
    if (at < 0) return undefined;
    const provider = selectedModelKey.slice(0, at);
    const name = selectedModelKey.slice(at + 1);
    return availableModels.find((m) => m.provider === provider && m.name === name);
  }, [selectedModelKey, availableModels]);
  const parakeet = model?.provider === 'parakeet';

  const languages = [
    ...WHISPER_LANGUAGES.filter((l) => l.code === 'auto' || l.code === 'auto-translate'),
    ...sortLanguagesWithPriority(
      WHISPER_LANGUAGES.filter((l) => l.code !== 'auto' && l.code !== 'auto-translate'),
      [defaultLanguage, ...(quickSelect ?? [])].filter(Boolean),
    ),
  ];

  const start = async () => {
    const started = await onStart({
      language: parakeet || language === 'auto' ? null : language,
      model: model?.name ?? null,
      provider: model?.provider ?? null,
    });
    if (started) onClose();
  };

  return (
    <IosSheet open={open} onClose={onClose} label="Transcribe again" width={520}>
      <h2 className="text-[20px] font-bold tracking-[-0.025em] text-ink">Transcribe again</h2>
      <p className="mt-2 text-[14px] leading-normal text-ink-secondary">
        A new pass over the recording replaces the transcript lines, and with them your line corrections. Speakers are
        separated again afterwards; the outcome stays until you write it again.
      </p>

      <div className={`${deskEyebrow} pb-2 pt-[18px]`}>Model</div>
      {availableModels.length > 0 ? (
        <div className="flex flex-wrap gap-[7px]">
          {availableModels.map((m) => {
            const key = `${m.provider}:${m.name}`;
            const on = key === selectedModelKey;
            return (
              <button
                key={key}
                type="button"
                onClick={() => setSelectedModelKey(key)}
                className={`rounded-full border-[1.5px] px-[13px] py-[7px] text-[13px] font-semibold hover:border-ink-muted ${
                  on ? 'border-ink bg-ink text-paper' : 'border-hairline text-ink-secondary'
                }`}
              >
                {m.displayName.replace(/^[^\p{L}\p{N}]+/u, '')}
              </button>
            );
          })}
        </div>
      ) : (
        <p className="text-[13px] text-ink-muted">{loadingModels ? 'Loading models…' : 'No transcription model is installed.'}</p>
      )}

      <div className={`${deskEyebrow} pb-2 pt-[18px]`}>Language</div>
      {parakeet ? (
        <p className="text-[12.5px] leading-[1.45] text-ink-secondary">
          Language selection isn&apos;t supported for Parakeet. It always detects automatically.
        </p>
      ) : (
        <select value={language} onChange={(e) => setLanguage(e.target.value)} className={select}>
          {languages.map((l) => (
            <option key={l.code} value={l.code}>
              {l.name}
            </option>
          ))}
        </select>
      )}

      <div className="mt-6 flex justify-end gap-2.5">
        <button
          type="button"
          onClick={onClose}
          className="rounded-[12px] border-[0.5px] border-ink/[0.18] bg-lift/60 px-[18px] py-[11px] text-[14px] font-semibold text-ink hover:bg-surface/90"
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={start}
          disabled={!model}
          className="rounded-[12px] bg-ink px-[18px] py-[11px] text-[14px] font-semibold text-paper hover:bg-ink/90 disabled:opacity-50"
        >
          Transcribe again
        </button>
      </div>
    </IosSheet>
  );
}
