/**
 * The interruption card's copy (design handoff v4, prototype `INT`): a call
 * taking the microphone, or the battery running low. Quoted exactly.
 */

export type InterruptionCause = 'call' | 'battery';

export interface InterruptionCopy {
  eyebrow: string;
  title: string;
  body: string;
  /** The ink button: what it does with the recording carries on or resumes. */
  primary: string;
  /** Eyebrow colour: muted for a pause, signal for a warning while recording carries on. */
  tone: 'muted' | 'signal';
}

export interface InterruptionInput {
  cause: InterruptionCause;
  /** Another app takes the microphone on the Mac instead of a call. */
  mac: boolean;
  /** "iPhone", "iPad", "Mac": the device the battery warning names. */
  deviceName: string;
  /** Battery level 0..1, for the battery cause. */
  batteryLevel: number | null;
}

export function interruptionCopy({ cause, mac, deviceName, batteryLevel }: InterruptionInput): InterruptionCopy {
  if (cause === 'battery') {
    const percent = Math.round((batteryLevel ?? 0) * 100);
    return {
      eyebrow: `Recording · battery at ${percent}%`,
      title: `The ${deviceName} may not last the meeting.`,
      body: 'Recording continues. Plug in if you can, or stop now and keep what you have. The outcome is written either way, once there is power.',
      primary: 'Keep recording',
      tone: 'signal',
    };
  }
  if (mac) {
    return {
      eyebrow: 'Paused · another app took the microphone',
      title: 'Another app has the microphone.',
      body: 'Skjald kept everything up to this point and resumes on its own when the microphone is free. Or resume now if the other app is done with it.',
      primary: 'Resume now',
      tone: 'muted',
    };
  }
  return {
    eyebrow: 'Paused · a FaceTime call took the microphone',
    title: 'A call has the microphone.',
    body: 'Skjald kept everything up to this point and resumes on its own when the call ends. Or resume now if the call is over.',
    primary: 'Resume now',
    tone: 'muted',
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
