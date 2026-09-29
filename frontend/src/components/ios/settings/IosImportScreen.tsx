'use client';

import React, { useEffect, useRef, useState } from 'react';
import { useRouter } from 'next/navigation';
import { AudioLines } from 'lucide-react';
import { useConfig } from '@/contexts/ConfigContext';
import { useImportAudio } from '@/hooks/useImportAudio';
import { Destination, sessionService } from '@/services/sessionService';
import { IosProcessingView, processingNote } from '../recording/IosProcessingView';
import { Eyebrow, TextField } from '../iosUi';
import { deviceWordNow } from '@/hooks/usePlatform';

/** Transcription speed for the "~3 min" estimate: about 3 minutes per 41 minutes of audio. */
const IMPORT_SECONDS_PER_SECOND = 180 / (41 * 60);

function stripExtension(filename: string): string {
  return filename.replace(/\.[^.]+$/, '');
}

/**
 * Import audio (design handoff §11), on iPhone a page rather than the desktop
 * dialog. Same pipeline as the dialog (`useImportAudio`), plus a title and a
 * tag; then Processing writes the outcome.
 */
export function IosImportScreen({ preselectedPath }: { preselectedPath: string | null }) {
  const router = useRouter();
  const { selectedLanguage, transcriptModelConfig } = useConfig();
  const [title, setTitle] = useState('');
  const [tag, setTag] = useState<string | null>(null);
  const [tags, setTags] = useState<string[]>([]);
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const asked = useRef(false);

  const { fileInfo, progress, status, error, selectFile, validateFile, startImport } = useImportAudio({
    onComplete: (result) => router.replace(`/processing?id=${encodeURIComponent(result.meeting_id)}`),
  });

  useEffect(() => {
    sessionService
      .listTags()
      .then((t) => setTags(t.map((x) => x.name)))
      .catch(() => {});
    sessionService
      .listDestinations()
      .then(setDestinations)
      .catch(() => {});
  }, []);

  // Straight to the picker (or the file handed over); cancelling goes back.
  useEffect(() => {
    if (asked.current) return;
    asked.current = true;
    (preselectedPath ? validateFile(preselectedPath) : selectFile()).then((info) => {
      if (info) setTitle(stripExtension(info.filename));
      else router.back();
    });
  }, [preselectedPath, selectFile, validateFile, router]);

  const change = async () => {
    const info = await selectFile();
    if (info) setTitle(stripExtension(info.filename));
  };

  const start = () => {
    if (!fileInfo) return;
    const parakeet = transcriptModelConfig.provider === 'parakeet';
    startImport(
      fileInfo.path,
      title.trim() || stripExtension(fileInfo.filename),
      parakeet || selectedLanguage === 'auto' ? null : selectedLanguage,
      transcriptModelConfig.model || null,
      transcriptModelConfig.provider || null,
      tag,
    );
  };

  if (status === 'processing' && fileInfo) {
    return (
      <IosProcessingView
        savedSeconds={fileInfo.duration_seconds}
        title={title.trim() || stripExtension(fileInfo.filename)}
        steps={[
          {
            label: 'Transcribed on device',
            meta: progress ? `${Math.round(progress.progress_percentage)}%` : undefined,
            state: 'busy',
          },
          { label: 'Writing the outcome', meta: 'from file', state: 'wait' },
          { label: 'Ready to send', meta: 'waits for you', state: 'wait' },
        ]}
        note={processingNote(fileInfo.duration_seconds * IMPORT_SECONDS_PER_SECOND, true, fileInfo.duration_seconds)}
      />
    );
  }

  const rule = tag ? destinations.find((d) => d.auto_tag && d.auto_tag.toLowerCase() === tag.toLowerCase()) : undefined;
  const minutes = fileInfo ? Math.max(1, Math.round(fileInfo.duration_seconds / 60)) : 0;
  const megabytes = fileInfo ? Math.max(1, Math.round(fileInfo.size_bytes / (1024 * 1024))) : 0;
  const estimate = fileInfo ? Math.max(1, Math.round((fileInfo.duration_seconds * IMPORT_SECONDS_PER_SECOND) / 60)) : 0;

  return (
    <div className="px-5 pb-12 pt-6">
      {fileInfo && (
        <div className="flex items-center gap-3.5 rounded-card border border-hairline p-4">
          <span className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl bg-ink text-surface">
            <AudioLines aria-hidden className="h-5 w-5" strokeWidth={1.8} />
          </span>
          <span className="min-w-0 flex-1">
            <span className="block truncate text-[15.5px] font-semibold text-ink">{fileInfo.filename}</span>
            <span className="mt-1 block font-mono text-meta uppercase tracking-[0.06em] text-ink-muted">
              {minutes} min · {megabytes} MB · Files
            </span>
          </span>
          <button type="button" onClick={change} className="min-h-11 shrink-0 text-[14px] font-semibold text-accent">
            Change
          </button>
        </div>
      )}
      {error && <p className="mt-3 text-[14.5px] leading-normal text-record">{error}</p>}

      <Eyebrow className="pb-2.5 pt-[26px]">Title</Eyebrow>
      <TextField label="Title" value={title} onChange={setTitle} placeholder="Name this session" />

      {tags.length > 0 && (
        <>
          <Eyebrow className="pb-2.5 pt-6">Tag</Eyebrow>
          <div className="flex flex-wrap gap-2">
            {tags.map((t) => {
              const on = tag?.toLowerCase() === t.toLowerCase();
              return (
                <button
                  key={t}
                  type="button"
                  aria-pressed={on}
                  onClick={() => setTag(on ? null : t)}
                  className={`min-h-11 rounded-full border-[1.5px] px-3.5 py-2 text-[14px] font-semibold ${
                    on ? 'border-ink bg-ink text-surface' : 'border-hairline text-ink-secondary'
                  }`}
                >
                  {t}
                </button>
              );
            })}
          </div>
          <p className="mt-3 text-[14.5px] leading-normal text-ink-secondary">
            {rule
              ? `${tag} sends its outcome to ${rule.name} automatically. Untag to keep it here.`
              : 'No automatic sending for this tag. You choose afterwards.'}
          </p>
        </>
      )}

      <Eyebrow className="pb-0.5 pt-[26px]">What happens</Eyebrow>
      {[
        ['01', `Transcribed on this ${deviceWordNow()}, speakers separated`, `~${estimate} min`],
        ['02', 'Outcome written, file kept in the vault', ''],
        ['03', 'Nothing is sent until you choose', ''],
      ].map(([n, text, meta], i) => (
        <div
          key={n}
          className={`flex items-center gap-3 border-t border-hairline py-[13px] ${i === 2 ? 'border-b' : ''}`}
        >
          <span className="w-[22px] font-mono text-meta text-ink-muted">{n}</span>
          <span className="flex-1 text-[15px] text-ink">{text}</span>
          {meta && <span className="font-mono text-meta text-ink-muted">{meta}</span>}
        </div>
      ))}

      <button
        type="button"
        onClick={start}
        disabled={!fileInfo}
        className="mt-[26px] w-full rounded-field bg-ink p-[17px] text-[16px] font-semibold text-surface active:opacity-90 disabled:opacity-40"
      >
        Transcribe on device
      </button>
    </div>
  );
}
