import { useEffect, useRef } from 'react';

// Runs `save` once when the component unmounts with unsaved changes.
//
// `useDebouncedCallback` already flushes on unmount, but only when a call is pending. A save
// that failed leaves the editor dirty with no timer running, so leaving the page would drop
// those edits without another attempt. `save` and `isDirty` are read through refs so the
// unmount always sees the latest values.
export function useSaveOnUnmount(isDirty: boolean, save: () => Promise<unknown> | void) {
  const isDirtyRef = useRef(isDirty);
  isDirtyRef.current = isDirty;
  const saveRef = useRef(save);
  saveRef.current = save;

  useEffect(() => {
    return () => {
      if (!isDirtyRef.current) return;
      const report = (error: unknown) => console.error('Failed to save unsaved changes on unmount:', error);
      try {
        Promise.resolve(saveRef.current()).catch(report);
      } catch (error) {
        report(error);
      }
    };
  }, []);
}
