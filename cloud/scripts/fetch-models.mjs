#!/usr/bin/env node
// Downloads the two speaker diarization models into MODELS_DIR (default ./models) and verifies them
// against sha256 values pinned below. They are the SAME files the Skjald app downloads
// (frontend/src-tauri/src/audio/diarization.rs), so embeddings are comparable with voice prints
// stored on the device. Idempotent: a file that is already there and verifies is left alone.
//   node scripts/fetch-models.mjs            (or: pnpm fetch-models)
// Needs `tar` with bzip2 support (macOS: built in; Debian: apt-get install bzip2).
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { createReadStream } from "node:fs";
import { mkdir, readFile, rename, rm, writeFile, access } from "node:fs/promises";
import path from "node:path";

const BASE = "https://github.com/k2-fsa/sherpa-onnx/releases/download";
export const MODELS = {
  segmentation: {
    url: `${BASE}/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2`,
    archiveSha256: "24615ee884c897d9d2ba09bb4d30da6bb1b15e685065962db5b02e76e4996488",
    file: "sherpa-onnx-pyannote-segmentation-3-0/model.onnx",
    sha256: "220ad67ca923bef2fa91f2390c786097bf305bceb5e261d4af67b38e938e1079",
  },
  embedding: {
    url: `${BASE}/speaker-recongition-models/nemo_en_titanet_small.onnx`,
    file: "nemo_en_titanet_small.onnx",
    sha256: "ad4a1802485d8b34c722d2a9d04249662f2ece5d28a7a039063ca22f515a789e",
  },
};

const sha256File = (p) =>
  new Promise((resolve, reject) => {
    const h = createHash("sha256");
    createReadStream(p).on("data", (d) => h.update(d)).on("error", reject).on("end", () => resolve(h.digest("hex")));
  });
const exists = (p) => access(p).then(() => true, () => false);

async function download(url, dest) {
  const res = await fetch(url, { redirect: "follow" });
  if (!res.ok) throw new Error(`download ${url}: HTTP ${res.status}`);
  await writeFile(dest, Buffer.from(await res.arrayBuffer()));
}

async function verified(p, sha) {
  return (await exists(p)) && (await sha256File(p)) === sha;
}

export async function fetchModels(dir = process.env.MODELS_DIR || "./models") {
  await mkdir(dir, { recursive: true });
  const seg = MODELS.segmentation;
  const emb = MODELS.embedding;

  if (await verified(path.join(dir, emb.file), emb.sha256)) console.log(`ok   ${emb.file}`);
  else {
    console.log(`fetching ${emb.file} ...`);
    const tmp = path.join(dir, `${emb.file}.part`);
    await download(emb.url, tmp);
    const got = await sha256File(tmp);
    if (got !== emb.sha256) {
      await rm(tmp, { force: true });
      throw new Error(`${emb.file}: sha256 ${got} does not match the pinned ${emb.sha256}`);
    }
    await rename(tmp, path.join(dir, emb.file));
  }

  if (await verified(path.join(dir, seg.file), seg.sha256)) console.log(`ok   ${seg.file}`);
  else {
    console.log(`fetching ${seg.file} ...`);
    const archive = path.join(dir, "segmentation.tar.bz2.part");
    await download(seg.url, archive);
    const got = await sha256File(archive);
    if (got !== seg.archiveSha256) {
      await rm(archive, { force: true });
      throw new Error(`segmentation archive: sha256 ${got} does not match the pinned ${seg.archiveSha256}`);
    }
    execFileSync("tar", ["-xjf", archive, "-C", dir], { stdio: "inherit" });
    await rm(archive, { force: true });
    if (!(await verified(path.join(dir, seg.file), seg.sha256))) throw new Error(`${seg.file}: missing or sha256 mismatch after extraction`);
  }
  console.log(`models ready in ${path.resolve(dir)}`);
}

if (import.meta.url === `file://${process.argv[1]}`) {
  fetchModels().catch((e) => {
    console.error(`fetch-models failed: ${e.message}`);
    process.exit(1);
  });
}
