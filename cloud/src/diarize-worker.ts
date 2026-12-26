// Child process: decodes the audio with ffmpeg, runs sherpa-onnx diarization and writes ONE JSON
// document to stdout. It runs in its own process so that (a) the CPU-heavy native call never blocks the
// service's event loop, (b) a cancelled job can SIGKILL it mid-run, (c) a native crash in
// onnxruntime (the app has seen TitaNet abort on long inputs) cannot take the service down, and
// (d) its memory is returned to the OS afterwards.
//   node diarize-worker.js <audioPath> <modelsDir> <maxSeconds> <maxEmbedSeconds>
// Erasable TypeScript only apart from the import below (tsx runs it in tests, tsc output in production).
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import path from "node:path";
import { clusterEmbeddings, CLUSTER_THRESHOLD, finishResult, SAMPLE_RATE, WINDOW_CLUSTER_STRIDE, type Embedder, type RawSegment } from "./diarize-core.js";

const require = createRequire(import.meta.url);

/** Seconds of audio diarized at once. Memory follows this, not the length of the recording. */
const WINDOW_SECONDS = Number(process.env.DIARIZE_WINDOW_SECONDS || 1200);

/** ffmpeg -> mono 16 kHz float32 samples of `[startSeconds, startSeconds + seconds)` (the shape the app feeds sherpa-onnx). */
function decode(audioPath: string, startSeconds: number, seconds: number): Promise<Float32Array> {
  return new Promise((resolve, reject) => {
    const ff = spawn("ffmpeg", ["-v", "error", "-nostdin", "-ss", String(startSeconds), "-i", audioPath, "-t", String(seconds), "-vn", "-ac", "1", "-ar", String(SAMPLE_RATE), "-f", "f32le", "-"], {
      stdio: ["ignore", "pipe", "pipe"],
    });
    const chunks: Buffer[] = [];
    let err = "";
    ff.stdout.on("data", (d: Buffer) => chunks.push(d));
    ff.stderr.on("data", (d: Buffer) => (err += d.toString()));
    ff.on("error", reject);
    ff.on("close", (code) => {
      if (code !== 0) return reject(new Error(`ffmpeg exited ${code}: ${err.slice(0, 300)}`));
      const buf = Buffer.concat(chunks);
      const out = new Float32Array(Math.floor(buf.length / 4));
      new Uint8Array(out.buffer).set(buf.subarray(0, out.length * 4));
      resolve(out);
    });
  });
}

async function main() {
  const [audioPath, modelsDir, maxSeconds, maxEmbedSeconds, speakerCap] = process.argv.slice(2) as [string, string, string, string, string];
  // The person's count, when they gave one: a cap on the voices kept, never a target. 0 is auto.
  const maxSpeakers = Number(speakerCap) > 0 ? Number(speakerCap) : undefined;
  const segModel = path.join(modelsDir, "sherpa-onnx-pyannote-segmentation-3-0", "model.onnx");
  const embModel = path.join(modelsDir, "nemo_en_titanet_small.onnx");
  const threads = Number(process.env.DIARIZE_THREADS || 1);

  const sherpa = require("sherpa-onnx-node");
  const sd = new sherpa.OfflineSpeakerDiarization({
    segmentation: { pyannote: { model: segModel }, numThreads: threads },
    embedding: { model: embModel, numThreads: threads },
    clustering: { numClusters: -1, threshold: CLUSTER_THRESHOLD },
    minDurationOn: 0.3, // sherpa-onnx's own defaults, which the app also leaves untouched
    minDurationOff: 0.5,
  });
  const extractor = new sherpa.SpeakerEmbeddingExtractor({ model: embModel, numThreads: threads });
  const embedder: Embedder = {
    embed(chunk) {
      const stream = extractor.createStream();
      stream.acceptWaveform({ samples: chunk, sampleRate: SAMPLE_RATE });
      stream.inputFinished();
      if (!extractor.isReady(stream)) return null;
      return extractor.compute(stream);
    },
  };

  // One window at a time, so memory does not grow with the recording. sherpa-onnx numbers its clusters
  // per window; the stride keeps them apart, and the same merge step the app uses within one run then
  // joins the same voice across windows by its embedding.
  const total = Number(maxSeconds);
  const segments: RawSegment[] = [];
  const embeddings = new Map<number, number[]>();
  let audioSeconds = 0;
  for (let w = 0, start = 0; start < total; w++, start += WINDOW_SECONDS) {
    const samples = await decode(audioPath, start, Math.min(WINDOW_SECONDS, total - start));
    if (samples.length < SAMPLE_RATE) break; // under a second: the end of the audio
    audioSeconds = start + samples.length / SAMPLE_RATE;
    const raw = sd.process(samples) as { start: number; end: number; speaker: number }[];
    const window: RawSegment[] = raw
      .filter((s) => s.end > s.start)
      .map((s) => ({ start: start + s.start, end: start + s.end, speaker: w * WINDOW_CLUSTER_STRIDE + s.speaker }));
    for (const [c, e] of clusterEmbeddings(window, samples, embedder, Number(maxEmbedSeconds), start)) embeddings.set(c, e);
    segments.push(...window);
  }
  segments.sort((a, b) => a.start - b.start);
  process.stdout.write(JSON.stringify({ ...finishResult(segments, embeddings, maxSpeakers), audioSeconds }));
}

main().then(
  () => process.exit(0),
  (e) => {
    process.stderr.write(String((e as Error)?.message ?? e));
    process.exit(1);
  },
);
