/**
 * The inline notice on the recording screen (design handoff v5, "Interrupted"): a call
 * taking the microphone, or the battery running low. The recording is paused for a call
 * and carries on for the battery; either way nothing recorded so far is lost.
 */

export type InterruptionCause = 'call' | 'battery';

export interface InterruptionNotice {
  text: string;
  /** The button beside it: resume the recording, or keep it going. */
  primary: string;
}

export interface InterruptionInput {
  cause: InterruptionCause;
  /** Another app takes the microphone on the Mac instead of a call. */
  mac: boolean;
  /** "iPhone", "iPad", "Mac": the device the battery warning names. */
  deviceName: string;
  /** Battery level 0..1, for the battery cause. */
  batteryLevel: number | null;
  /** Where the recording is, as the counter shows it ("12:41"). */
  clock: string;
}

export function interruptionNotice({ cause, mac, deviceName, batteryLevel, clock }: InterruptionInput): InterruptionNotice {
  if (cause === 'battery') {
    const percent = Math.round((batteryLevel ?? 0) * 100);
    return {
      text: `The ${deviceName} is at ${percent}%. Recording continues. Plug in if you can.`,
      primary: 'Keep recording',
    };
  }
  return {
    text: `${mac ? 'Another app took the microphone' : 'A call came in'}. Recording paused itself at ${clock}. Nothing was lost.`,
    primary: 'Resume',
  };
}

/** A call outranks the battery warning: the recording is paused, so that is the one to answer. */
export function activeInterruption(state: {
  interruptedAt: number | null;
  lowBattery: number | null;
}): InterruptionCause | null {
  if (state.interruptedAt !== null) return 'call';
  return state.lowBattery !== null ? 'battery' : null;
}
