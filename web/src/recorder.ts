/** Records the microphone with MediaRecorder. Edge and Chrome on Windows 11 give audio/webm (Opus), which Skjald Cloud's ffmpeg reads. */

const TYPES = ["audio/webm;codecs=opus", "audio/webm", "audio/ogg;codecs=opus", "audio/mp4"];

export function pickMime(supported: (t: string) => boolean = (t) => typeof MediaRecorder !== "undefined" && MediaRecorder.isTypeSupported(t)): string | null {
  return TYPES.find(supported) ?? null;
}

export function extensionFor(mime: string): string {
  if (mime.includes("webm")) return "webm";
  if (mime.includes("ogg")) return "ogg";
  if (mime.includes("mp4")) return "m4a";
  return "audio";
}

export interface Take {
  blob: Blob;
  mime: string;
  seconds: number;
}

export interface Recording {
  /** Stops and returns the audio. */
  stop: () => Promise<Take>;
  /** Stops and throws the audio away. */
  discard: () => void;
  /** 0..1, how loud the microphone is right now. */
  level: () => number;
  /** Seconds recorded so far, not counting time paused. */
  elapsed: () => number;
  pause: () => void;
  resume: () => void;
  paused: () => boolean;
}

/** Asks for the microphone and starts. Rejects with a message a person can act on. */
export async function startRecording(): Promise<Recording> {
  if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") {
    throw new Error("This browser cannot record. Use current Edge or Chrome, on an address that starts with https.");
  }
  const mime = pickMime();
  if (!mime) throw new Error("This browser cannot record audio in a format Skjald reads. Use current Edge or Chrome.");
  let stream: MediaStream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, channelCount: 1 } });
  } catch (e) {
    const name = e instanceof DOMException ? e.name : "";
    if (name === "NotAllowedError" || name === "SecurityError") throw new Error("The microphone is blocked. Allow it in the address bar (the lock icon), then try again.");
    if (name === "NotFoundError" || name === "OverconstrainedError") throw new Error("No microphone found. Plug one in and try again.");
    throw new Error("Could not start the microphone. Another program may be using it.");
  }

  const chunks: Blob[] = [];
  const rec = new MediaRecorder(stream, { mimeType: mime, audioBitsPerSecond: 32000 });
  rec.ondataavailable = (e) => e.data.size > 0 && chunks.push(e.data);

  // A level meter, so a muted or wrong microphone is seen at once and not after an hour.
  const ctx = new AudioContext();
  const analyser = ctx.createAnalyser();
  analyser.fftSize = 512;
  ctx.createMediaStreamSource(stream).connect(analyser);
  const buf = new Uint8Array(analyser.fftSize);

  let runningSince: number | null = performance.now();
  let banked = 0;
  const elapsed = () => banked + (runningSince === null ? 0 : (performance.now() - runningSince) / 1000);
  const release = () => {
    stream.getTracks().forEach((t) => t.stop());
    void ctx.close();
  };

  // One-second slices: if the page dies the pieces are not one huge buffer.
  rec.start(1000);
  return {
    level: () => {
      analyser.getByteTimeDomainData(buf);
      let peak = 0;
      for (const v of buf) peak = Math.max(peak, Math.abs(v - 128));
      return Math.min(1, peak / 64);
    },
    elapsed,
    paused: () => rec.state === "paused",
    pause: () => {
      if (rec.state !== "recording") return;
      banked = elapsed();
      runningSince = null;
      rec.pause();
    },
    resume: () => {
      if (rec.state !== "paused") return;
      runningSince = performance.now();
      rec.resume();
    },
    stop: () =>
      new Promise<Take>((resolve) => {
        const seconds = elapsed();
        rec.onstop = () => {
          release();
          resolve({ blob: new Blob(chunks, { type: mime }), mime, seconds });
        };
        rec.stop();
      }),
    discard: () => {
      rec.onstop = null;
      if (rec.state !== "inactive") rec.stop();
      release();
    },
  };
}
