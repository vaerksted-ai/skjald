'use client';

import React, { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Share } from 'lucide-react';
import { toast } from 'sonner';
import { deviceWordNow } from '@/hooks/usePlatform';
import { IosSwitch } from '@/components/ios/iosUi';
import { deskEyebrow } from './deskUi';

type Format = 'pdf' | 'docx' | 'md' | 'mail';

const FORMATS: [Format, string, string][] = [
  ['pdf', 'PDF', 'For clients and archives — carries the consent record.'],
  ['docx', 'Word', 'Editable, with headings and speaker names.'],
  ['md', 'Markdown', 'For a wiki or a repo.'],
  ['mail', 'Email recap', 'Plain text, actions on top, ready to send.'],
];

/**
 * Export popover from the session toolbar (design prototype, iPad/Mac): a
 * format and Speaker names. Files go to Downloads (the iPad's share sheet on
 * iPad); the email recap opens a draft.
 */
export function DeskExportPopover({
  meetingId,
  open,
  onOpenChange,
}: {
  meetingId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const [format, setFormat] = useState<Format>('pdf');
  const [names, setNames] = useState(true);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    setDone(null);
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

  const run = async () => {
    setBusy(true);
    try {
      if (format === 'mail') {
        const url = await invoke<string>('api_export_email', { meetingId });
        await invoke('open_external_url', { url });
        setDone('Draft ready in Mail');
      } else {
        const include = { outcome: true, transcript: true, speakers: names, recording: false };
        const files = await invoke<string[]>('api_export_session', { meetingId, format, include });
        const saved = await invoke<string[]>('export_deliver', { files });
        setDone(saved.length ? 'Saved to Downloads' : 'Shared');
      }
    } catch (e) {
      toast.error('The export could not be made', { description: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(false);
    }
  };

  const label = FORMATS.find((f) => f[0] === format)![1];

  return (
    <div ref={root} className="relative">
      <button
        type="button"
        onClick={() => onOpenChange(!open)}
        aria-label="Export"
        aria-expanded={open}
        className={`flex h-9 w-9 items-center justify-center rounded-[11px] border-[0.5px] border-ink/[0.18] text-ink shadow-[inset_0_1px_0_rgba(255,255,255,0.9)] hover:bg-surface-raised/90 ${
          open ? 'bg-surface-raised/95' : 'bg-lift/60'
        }`}
      >
        <Share className="h-[15px] w-[15px]" strokeWidth={1.9} />
      </button>
      {open && (
        <div className="absolute right-0 top-11 z-50 w-[298px] animate-rise rounded-card border-[0.5px] border-ink/[0.16] bg-surface/[0.96] p-2 shadow-[0_20px_50px_rgba(17,17,16,0.18)] backdrop-blur-[30px] backdrop-saturate-[1.8] motion-reduce:animate-none">
          <div className={`${deskEyebrow} px-2.5 pb-1.5 pt-2`}>Export</div>
          {FORMATS.map(([key, name, sub]) => {
            const on = key === format;
            return (
              <button
                key={key}
                type="button"
                role="radio"
                aria-checked={on}
                onClick={() => {
                  setFormat(key);
                  setDone(null);
                }}
                className={`flex w-full items-center gap-2.5 rounded-[10px] px-2.5 py-[9px] text-left hover:bg-surface-raised/90 ${
                  on ? 'bg-accent/[0.06]' : ''
                }`}
              >
                <span
                  className={`h-[15px] w-[15px] shrink-0 rounded-full border-[1.5px] ${
                    on ? 'border-accent bg-accent' : 'border-ink-muted'
                  }`}
                />
                <span className="flex-1">
                  <span className="block text-[14px] font-semibold text-ink">{name}</span>
                  <span className="mt-px block text-[12px] leading-[1.4] text-ink-secondary">{sub}</span>
                </span>
              </button>
            );
          })}
          {format !== 'mail' && (
            <button
              type="button"
              role="switch"
              aria-checked={names}
              onClick={() => {
                setNames(!names);
                setDone(null);
              }}
              className="mt-1.5 flex w-full items-center gap-2.5 border-t border-hairline px-2.5 py-[11px] text-left hover:bg-surface-raised/90"
            >
              <span className="flex-1 text-[13.5px] text-ink">Speaker names</span>
              <IosSwitch on={names} />
            </button>
          )}
          <button
            type="button"
            onClick={run}
            disabled={busy}
            className="mt-1.5 w-full rounded-[11px] bg-ink p-[11px] text-[14px] font-semibold text-surface hover:bg-ink/90 disabled:opacity-60"
          >
            {done ?? `Export as ${label}`}
          </button>
          <div className="px-2.5 pb-1.5 pt-[9px] text-[11.5px] leading-[1.45] text-ink-secondary">
            {names || format === 'mail'
              ? `Nothing leaves this ${deviceWordNow()} until you choose where the file goes.`
              : 'Names become Speaker A, B, C — sensible when the file leaves the building.'}
          </div>
        </div>
      )}
    </div>
  );
}
