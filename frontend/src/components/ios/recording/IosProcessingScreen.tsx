'use client';

import React, { useCallback, useEffect, useRef, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { useConfig } from '@/contexts/ConfigContext';
import { sessionService } from '@/services/sessionService';
import { IosProcessingView, ProcessingStep, processingNote } from './IosProcessingView';

interface ProcessingInfo {
  title: string;
  duration: number;
  markerCount: number;
  imported: boolean;
  tag: string | null;
  ruleDestination: string | null;
  estimateSeconds: number;
}

interface Delivery {
  status: string;
  event_type: string;
}

type OutcomeState = 'writing' | 'written' | 'failed';

const POLL_MS = 2000;
/** The outcome is written once per visit; a reload must not start it twice. */
const started = new Set<string>();

/**
 * Processing for a just-saved session (design prototype): starts writing the
 * outcome, follows its progress, and - when the tag has a rule - the automatic
 * send. Leaving is fine: the work runs in the Rust core, and the outcome-ready
 * notification says when it is done.
 */
export function IosProcessingScreen({ meetingId }: { meetingId: string }) {
  const router = useRouter();
  const { selectedLanguage } = useConfig();
  const [info, setInfo] = useState<ProcessingInfo | null>(null);
  const [outcome, setOutcome] = useState<OutcomeState>('writing');
  const [error, setError] = useState<string | null>(null);
  const [sent, setSent] = useState(false);
  const outcomeRef = useRef(outcome);
  outcomeRef.current = outcome;
  // While the write request is in flight the summary row may still show the
  // previous attempt ("failed"); the poll must not read that as this attempt.
  const requesting = useRef(false);

  const write = useCallback(async () => {
    setOutcome('writing');
    setError(null);
    requesting.current = true;
    try {
      await invoke('api_write_outcome', { meetingId });
    } catch (e) {
      setOutcome('failed');
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      requesting.current = false;
    }
  }, [meetingId]);

  useEffect(() => {
    invoke<ProcessingInfo>('api_get_processing_info', { meetingId }).then(setInfo).catch(console.error);
    if (!started.has(meetingId)) {
      started.add(meetingId);
      write();
    }
  }, [meetingId, write]);

  // Follow the outcome, then the automatic send.
  useEffect(() => {
    let stopped = false;
    const poll = async () => {
      if (stopped) return;
      try {
        if (outcomeRef.current === 'writing' && !requesting.current) {
          const summary = await invoke<{ status: string; error?: string | null }>('api_get_summary', { meetingId });
          if (summary.status === 'completed') setOutcome('written');
          else if (['failed', 'cancelled', 'error'].includes(summary.status)) {
            setOutcome('failed');
            setError(summary.error ?? null);
          } else if (summary.status === 'idle') {
            // A completed attempt with nothing in it (api_get_summary reports it as idle).
            setOutcome('failed');
            setError('The model wrote nothing');
          }
        } else if (outcomeRef.current === 'written' && info?.ruleDestination && !sent) {
          const sends = await invoke<Delivery[]>('api_list_meeting_sends', { meetingId });
          if (sends.some((d) => d.status === 'success')) setSent(true);
        }
      } catch (e) {
        console.warn('[Processing] poll failed:', e);
      }
    };
    poll();
    const timer = setInterval(poll, POLL_MS);
    return () => {
      stopped = true;
      clearInterval(timer);
    };
  }, [meetingId, info?.ruleDestination, sent]);

  const markers = info?.markerCount ?? 0;
  const language = selectedLanguage && selectedLanguage !== 'auto' ? selectedLanguage.toUpperCase() : undefined;
  const rule = info?.ruleDestination ?? null;

  const steps: ProcessingStep[] = [
    { label: 'Transcribed on device', meta: language, state: 'done' },
    {
      label: 'Writing the outcome',
      meta: info?.imported ? 'from file' : `${markers} ${markers === 1 ? 'marker' : 'markers'}`,
      state: outcome === 'written' ? 'done' : outcome === 'failed' ? 'failed' : 'busy',
    },
    rule
      ? {
          label: `Sent to ${rule}`,
          meta: `${info?.tag} · automatic`,
          state: outcome === 'written' ? (sent ? 'done' : 'busy') : 'wait',
        }
      : { label: 'Ready to send', meta: 'waits for you', state: outcome === 'written' ? 'done' : 'wait' },
  ];

  const openSession = () => {
    sessionService.markOpened(meetingId).catch(() => {});
    router.push(`/meeting-details?id=${meetingId}`);
  };

  return (
    <IosProcessingView
      savedSeconds={info?.duration ?? 0}
      title={info?.title ?? ''}
      steps={steps}
      note={
        outcome === 'failed'
          ? `The outcome could not be written${error ? `: ${error}` : ''}. The recording and the transcript are kept.`
          : processingNote(info?.estimateSeconds ?? 0, info?.imported, info?.duration)
      }
      onSeeOutcome={openSession}
      secondaryAction={outcome === 'failed' ? { label: 'Write it again', onClick: write } : undefined}
    />
  );
}
