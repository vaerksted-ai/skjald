import { useEffect, useMemo, useRef } from 'react';
import debounce from 'lodash/debounce';

interface UseDebouncedCallbackOptions {
  wait: number;
  maxWait?: number;
}

// Debounces `callback` without going stale: the debounced function is created once per
// (wait, maxWait) pair and always invokes the latest callback via a ref. Pending calls are
// flushed (not dropped) on unmount so an edit made just before navigating away still saves.
export function useDebouncedCallback<Args extends unknown[]>(
  callback: (...args: Args) => void,
  { wait, maxWait }: UseDebouncedCallbackOptions
) {
  const callbackRef = useRef(callback);
  callbackRef.current = callback;

  const debounced = useMemo(
    () => debounce((...args: Args) => callbackRef.current(...args), wait, { maxWait, trailing: true }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [wait, maxWait]
  );

  useEffect(() => {
    return () => {
      debounced.flush();
    };
  }, [debounced]);

  return debounced;
}
