'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { type AskAnswer, sessionService } from '@/services/sessionService';

export type AskStatus = 'idle' | 'loading' | 'answered' | 'error';

/**
 * The Ask bar's state: the latest question about this session and its answer.
 * Switching session, or closing the card, starts over; an answer that arrives
 * after that (or after unmounting) is ignored.
 */
export function useSessionAsk({ meetingId, language }: { meetingId: string; language?: string }) {
  const [draft, setDraft] = useState('');
  const [status, setStatus] = useState<AskStatus>('idle');
  const [question, setQuestion] = useState('');
  const [answer, setAnswer] = useState<AskAnswer | null>(null);
  const [error, setError] = useState<string | null>(null);
  const request = useRef(0);

  const close = useCallback(() => {
    request.current++;
    setStatus('idle');
    setQuestion('');
    setAnswer(null);
    setError(null);
  }, []);

  useEffect(() => {
    close();
    setDraft('');
    return () => {
      request.current++;
    };
  }, [meetingId, close]);

  const submit = useCallback(
    async (text: string) => {
      const asked = text.trim();
      if (!asked) return;
      const mine = ++request.current;
      setQuestion(asked);
      setDraft('');
      setAnswer(null);
      setError(null);
      setStatus('loading');
      try {
        const result = await sessionService.ask(meetingId, asked, language);
        if (mine !== request.current) return;
        setAnswer(result);
        setStatus('answered');
      } catch (e) {
        if (mine !== request.current) return;
        setError(e instanceof Error ? e.message : String(e));
        setStatus('error');
      }
    },
    [meetingId, language],
  );

  const retry = useCallback(() => submit(question), [submit, question]);

  return { draft, setDraft, status, question, answer, error, submit, retry, close };
}
