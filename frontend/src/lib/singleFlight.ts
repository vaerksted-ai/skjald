/**
 * A gate that lets one async run be in flight at a time. A caller that arrives while a
 * run is under way joins it (and gets its result) instead of starting a second one.
 *
 * Create one at module level to share it between separate callers, each of which brings
 * its own `start`: the post-stop work is reachable from several places at once (the
 * in-app Stop, the tray, a shortcut), and running it twice saves the meeting twice.
 */
export function createSingleFlight<R>(): (start: () => Promise<R>) => Promise<R> {
  let inFlight: Promise<R> | null = null;

  return (start) => {
    if (inFlight) return inFlight;
    const current: Promise<R> = start().finally(() => {
      if (inFlight === current) inFlight = null;
    });
    inFlight = current;
    return current;
  };
}
