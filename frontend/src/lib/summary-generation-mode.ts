// Remembers which summary generations were started in "insert below" mode, so one that is
// still running when the user leaves the meeting finishes the same way when they come back
// (otherwise the restored generation falls back to replacing their notes).
//
// Keyed by meeting and attempt token. localStorage rather than sessionStorage so it also
// survives an app restart while the backend job is still pending.

const PREFIX = 'skjald.summaryInsertBelow.';

const keyFor = (meetingId: string, processId: string) => `${PREFIX}${meetingId}:${processId}`;

function store(): Storage | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
}

export function rememberInsertBelow(meetingId: string, processId: string): void {
  try {
    const storage = store();
    if (!storage) return;
    // One live attempt per meeting: drop entries left behind by earlier attempts.
    const stale: string[] = [];
    for (let index = 0; index < storage.length; index += 1) {
      const key = storage.key(index);
      if (key?.startsWith(`${PREFIX}${meetingId}:`)) stale.push(key);
    }
    stale.forEach(key => storage.removeItem(key));
    storage.setItem(keyFor(meetingId, processId), '1');
  } catch {
    // Storage can be unavailable or full; the generation still works, it just replaces notes.
  }
}

export function wasInsertBelow(meetingId: string, processId: string): boolean {
  try {
    return store()?.getItem(keyFor(meetingId, processId)) === '1';
  } catch {
    return false;
  }
}

export function forgetGenerationMode(meetingId: string, processId: string): void {
  try {
    store()?.removeItem(keyFor(meetingId, processId));
  } catch {
    // Nothing to clean up if storage is unavailable.
  }
}
