'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { type AskAnswer, sessionService } from '@/services/sessionService';

export type AskScope = 'session' | 'all';
export type AskStatus = 'idle' | 'loading' | 'answered' | 'error';

/**
 * The Ask tab's state: the latest question and its answer, from this session
 * or from every kept one. Switching scope, or session, starts over; an answer
 * that arrives after that (or after unmounting) is ignored.
 */
export function useSessionAsk({ meetingId, language }: { meetingId: string; language?: string }) {
  const [scope, setScopeState] = useState<AskScope>('session');
  const [draft, setDraft] = useState('');
  const [status, setStatus] = useState<AskStatus>('idle');
  const [question, setQuestion] = useState('');
  const [answer, setAnswer] = useState<AskAnswer | null>(null);
  const [error, setError] = useState<string | null>(null);
  const request = useRef(0);

  const reset = useCallback(() => {
    request.current++;
    setDraft('');
    setStatus('idle');
    setQuestion('');
    setAnswer(null);
    setError(null);
  }, []);

  useEffect(() => {
    reset();
    return () => {
      request.current++;
    };
  }, [meetingId, reset]);

  const setScope = useCallback(
    (next: AskScope) => {
      if (next === scope) return;
      reset();
      setScopeState(next);
    },
    [scope, reset],
  );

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
        const result = await sessionService.ask(scope === 'all' ? null : meetingId, asked, language);
        if (mine !== request.current) return;
        setAnswer(result);
        setStatus('answered');
      } catch (e) {
        if (mine !== request.current) return;
        setError(e instanceof Error ? e.message : String(e));
        setStatus('error');
      }
    },
    [scope, meetingId, language],
  );

  const retry = useCallback(() => submit(question), [submit, question]);

  return { scope, setScope, draft, setDraft, status, question, answer, error, submit, retry };
}
