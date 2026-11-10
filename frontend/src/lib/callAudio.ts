/**
 * "Capture call audio" on the recording screen (iPhone and iPad). iOS gives an app no way to
 * hear another app, so the person starts a system broadcast that carries what other apps play
 * (the other people in a call) into Skjald; docs/IOS_SYSTEM_AUDIO.md. Pure: the screen feeds in
 * what the core reported (`call_audio_status`) and gets back what to show.
 *
 * Copy is a draft: it is not from the design handoff and has had no legal read.
 */

/**
 * Can Skjald hear the other side of a call on this device? Desktops: yes. iPhone and iPad: only in
 * a build that carries the broadcast extension, which is what `supported` in `call_audio_status`
 * reports. Every line of copy that says "the room only" or promises a call asks this first.
 */
export function hearsSystemAudio(kind: 'iphone' | 'ipad' | 'mac' | 'other', callAudioSupported: boolean): boolean {
  if (kind === 'mac' || kind === 'other') return true;
  return callAudioSupported;
}

/** The settings row on iPhone and iPad: why the call cannot be recorded, or how it can. */
export function touchCallAudioDescription(os: 'iOS' | 'iPadOS', callAudioSupported: boolean): string {
  return callAudioSupported
    ? 'While recording, tap Capture call audio to also record what other apps play, such as the other side of a call. Ordinary phone and FaceTime calls cannot be captured.'
    : `${os} cannot record the other side of a call. Use the Mac when you need both.`;
}

/** What `call_audio_status` answers. `supported` is false off iOS and in a build without the extension. */
export interface CallAudioStatus {
  supported: boolean;
  /** `unsupported` | `off` (no broadcast) | `live` (call audio is flowing in) | `ended`. */
  state: 'unsupported' | 'off' | 'live' | 'ended';
}

export const CALL_AUDIO_UNSUPPORTED: CallAudioStatus = { supported: false, state: 'unsupported' };

export interface CallAudioView {
  /** False: render nothing at all (unsupported, or no recording running). */
  visible: boolean;
  /** The button: tapping it opens iOS's broadcast sheet. Null when already on. */
  action: string | null;
  /** The status line next to or under it. */
  line: string;
  on: boolean;
}

/**
 * What the control says. It exists only while a recording runs: a broadcast started with no
 * recording would capture nothing the person asked for.
 */
export function callAudioView(status: CallAudioStatus, recording: boolean): CallAudioView {
  if (!status.supported || !recording) return { visible: false, action: null, line: '', on: false };
  switch (status.state) {
    case 'live':
      return { visible: true, action: null, line: 'Call audio is being recorded', on: true };
    case 'ended':
      return {
        visible: true,
        action: 'Capture call audio again',
        line: 'The call audio stopped. Only the microphone is recording now.',
        on: false,
      };
    default:
      return {
        visible: true,
        action: 'Capture call audio',
        line: 'Also record what other apps play, such as the other people in a call.',
        on: false,
      };
  }
}

/** Shown under the button after a tap, while iOS's own sheet is up: what it will ask, in plain words. */
export const CALL_AUDIO_SHEET_HINT =
  'Tap the broadcast button, choose Skjald call audio, then Start Broadcast. Only sound from other apps is kept. Your screen is not recorded.';

/** How often the status is read while the control is showing. */
export const CALL_AUDIO_POLL_MS = 2000;
