'use client';

import React, { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Check } from 'lucide-react';
import { toast } from 'sonner';
import { isIOSPhoneNow, deviceWordNow } from '@/hooks/usePlatform';
import { sessionService } from '@/services/sessionService';
import { Eyebrow, IosSwitch } from '../iosUi';

type Format = 'pdf' | 'docx' | 'md' | 'mail';
type IncludeKey = 'outcome' | 'transcript' | 'speakers' | 'recording';

const FORMATS: [Format, string, string][] = [
  ['pdf', 'PDF', 'For clients and archives — carries the consent record.'],
  ['docx', 'Word', 'Editable, with headings and speaker names.'],
  ['md', 'Markdown', 'For a wiki or a repo.'],
  ['mail', 'Email recap', 'Plain text, actions on top, ready to send.'],
];

function megabytes(bytes: number | null): string {
  return bytes ? `${Math.max(1, Math.round(bytes / (1024 * 1024)))} MB` : 'the audio file';
}

/**
 * Export (design prototype): a format and what to include. The file goes to
 * the share sheet on iPhone (Save to Files, Mail, AirDrop) and to Downloads on
 * desktop; the email recap opens a draft. Nothing is sent by Skjald itself.
 */
export function IosExportScreen({ meetingId }: { meetingId: string }) {
  const [format, setFormat] = useState<Format>('pdf');
  const [include, setInclude] = useState<Record<IncludeKey, boolean>>({
    outcome: true,
    transcript: true,
    speakers: true,
    recording: false,
  });
  const [audioBytes, setAudioBytes] = useState<number | null>(null);
  const [hasAudio, setHasAudio] = useState(false);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string | null>(null);

  useEffect(() => {
    sessionService
      .getSession(meetingId)
      .then((s) => {
        setHasAudio(!!s.audioPath);
        setAudioBytes(s.audioBytes ?? null);
      })
      .catch(() => {});
  }, [meetingId]);

  const toggle = (key: IncludeKey) => {
    setDone(null);
    setInclude((prev) => ({ ...prev, [key]: !prev[key] }));
  };

  const run = async () => {
    setBusy(true);
    try {
      if (format === 'mail') {
        const url = await invoke<string>('api_export_email', { meetingId });
        await invoke('open_external_url', { url });
        setDone('Draft ready in Mail');
      } else {
        const files = await invoke<string[]>('api_export_session', { meetingId, format, include });
        const saved = await invoke<string[]>('export_deliver', { files });
        if (!isIOSPhoneNow() && saved.length) setDone('Saved to Downloads');
      }
    } catch (e) {
      toast.error('The export could not be made', { description: e instanceof Error ? e.message : String(e) });
    } finally {
      setBusy(false);
    }
  };

  const includes: [IncludeKey, string, string][] = [
    ['outcome', 'The outcome', 'Summary, decisions, actions and your notes.'],
    ['transcript', 'Full transcript', 'Every line, with timestamps and gaps.'],
    ['speakers', 'Speaker names', 'Off replaces names with Speaker A, B, C.'],
    ...(hasAudio
      ? ([['recording', 'The recording', `Adds ${megabytes(audioBytes)}. Rarely what anyone wants.`]] as [
          IncludeKey,
          string,
          string,
        ][])
      : []),
  ];

  const note = !include.speakers
    ? 'Names become Speaker A, B, C. Sensible when the file leaves the building.'
    : include.recording
      ? 'The recording travels with the file. Consider whether it has to.'
      : `Nothing leaves this ${deviceWordNow()} until you choose where the file goes.`;
  const label = FORMATS.find((f) => f[0] === format)![1];

  return (
    <div className="px-5 pb-12 pt-6">
      <Eyebrow className="pb-0.5">Format</Eyebrow>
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
            className="flex w-full items-center gap-3 border-t border-hairline py-[15px] pr-2.5 text-left active:bg-surface-raised"
          >
            <span
              className={`flex h-[19px] w-[19px] shrink-0 items-center justify-center rounded-full border-[1.5px] text-surface ${
                on ? 'border-accent bg-accent' : 'border-ink-muted'
              }`}
            >
              {on && <Check className="h-3 w-3" strokeWidth={3} />}
            </span>
            <span className="flex-1">
              <span className="block text-[16px] font-semibold text-ink">{name}</span>
              <span className="mt-0.5 block text-[14.5px] leading-[1.45] text-ink-secondary">{sub}</span>
            </span>
          </button>
        );
      })}

      {format !== 'mail' && (
        <>
          <Eyebrow className="mt-0.5 border-t border-hairline pb-0.5 pt-[26px]">Include</Eyebrow>
          {includes.map(([key, name, sub]) => (
            <button
              key={key}
              type="button"
              role="switch"
              aria-checked={include[key]}
              onClick={() => toggle(key)}
              className="flex w-full items-center gap-4 border-t border-hairline py-4 text-left"
            >
              <span className="flex-1">
                <span className="block text-[16px] font-semibold text-ink">{name}</span>
                <span className="mt-0.5 block text-[14.5px] leading-[1.45] text-ink-secondary">{sub}</span>
              </span>
              <IosSwitch on={include[key]} />
            </button>
          ))}
        </>
      )}
      <p className="border-t border-hairline pt-5 text-[14.5px] leading-normal text-ink-secondary">{note}</p>
      <button
        type="button"
        onClick={run}
        disabled={busy}
        className="mt-6 w-full rounded-field bg-ink p-[17px] text-[16px] font-semibold text-surface active:opacity-90 disabled:opacity-60"
      >
        {done ?? `Export as ${label}`}
      </button>
    </div>
  );
}
