// Speech-model download state (src/lib/speechModelDownload.ts). Run: node tests/lib/speechModelDownload.test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import ts from 'typescript';
import { fileURLToPath } from 'node:url';

const modulePath = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'src', 'lib', 'speechModelDownload.ts');

function loadTsModule(filePath) {
  const compiled = ts.transpileModule(fs.readFileSync(filePath, 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
  }).outputText;
  const module = { exports: {} };
  new Function('exports', 'module', compiled)(module.exports, module);
  return module.exports;
}

const {
  SPEECH_MODEL_DOWNLOAD_EVENTS,
  applySpeechModelProgress,
  finishSpeechModelDownload,
  currentSpeechModelDownload,
} = loadTsModule(modulePath);

// Parakeet alone: the behaviour the Home card had before.
{
  let d = applySpeechModelProgress({}, 'parakeet', { modelName: 'parakeet-tdt-0.6b-v3-int8', progress: 41.6 });
  assert.deepEqual(currentSpeechModelDownload(d), { engine: 'parakeet', model: 'parakeet-tdt-0.6b-v3-int8', percent: 42 });
  d = applySpeechModelProgress(d, 'parakeet', { modelName: 'parakeet-tdt-0.6b-v3-int8', progress: 100 });
  assert.equal(currentSpeechModelDownload(d), null, 'reaching 100% drops the card');
}

// Percent is clamped to 0-99 while downloading.
{
  const d = applySpeechModelProgress({}, 'whisper', { modelName: 'small', progress: 99.7 });
  assert.equal(currentSpeechModelDownload(d).percent, 99);
  const e = applySpeechModelProgress({}, 'whisper', { modelName: 'small', progress: -3 });
  assert.equal(currentSpeechModelDownload(e).percent, 0);
}

// Whisper downloads now show too.
{
  const d = applySpeechModelProgress({}, 'whisper', { modelName: 'large-v3-turbo', progress: 12 });
  assert.equal(currentSpeechModelDownload(d).engine, 'whisper');
}

// Parakeet cancels through a progress event with a status.
{
  let d = applySpeechModelProgress({}, 'parakeet', { modelName: 'p', progress: 30 });
  d = applySpeechModelProgress(d, 'parakeet', { modelName: 'p', progress: 0, status: 'cancelled' });
  assert.equal(currentSpeechModelDownload(d), null);
}

// Two at once: the card shows the least complete, and stays until both finish.
{
  let d = applySpeechModelProgress({}, 'parakeet', { modelName: 'p', progress: 80 });
  d = applySpeechModelProgress(d, 'whisper', { modelName: 'w', progress: 20 });
  assert.equal(currentSpeechModelDownload(d).model, 'w');
  d = finishSpeechModelDownload(d, 'whisper', 'w');
  assert.equal(currentSpeechModelDownload(d).model, 'p');
  d = finishSpeechModelDownload(d, 'parakeet', 'p');
  assert.equal(currentSpeechModelDownload(d), null);
}

// A terminal event for another model leaves this one alone.
{
  let d = applySpeechModelProgress({}, 'whisper', { modelName: 'w', progress: 20 });
  d = finishSpeechModelDownload(d, 'whisper', 'other');
  assert.equal(currentSpeechModelDownload(d).model, 'w');
  d = finishSpeechModelDownload(d, 'parakeet', 'w');
  assert.equal(currentSpeechModelDownload(d).model, 'w', 'same model name, different engine');
}

// A terminal event without a model name clears that engine only.
{
  let d = applySpeechModelProgress({}, 'whisper', { modelName: 'w', progress: 20 });
  d = applySpeechModelProgress(d, 'parakeet', { modelName: 'p', progress: 50 });
  d = finishSpeechModelDownload(d, 'whisper', undefined);
  assert.equal(currentSpeechModelDownload(d).engine, 'parakeet');
}

// Progress events without a model name still track (and finish) as one download.
{
  let d = applySpeechModelProgress({}, 'parakeet', { progress: 10 });
  d = applySpeechModelProgress(d, 'parakeet', { progress: 20 });
  assert.equal(Object.keys(d).length, 1);
  d = finishSpeechModelDownload(d, 'parakeet', undefined);
  assert.equal(currentSpeechModelDownload(d), null);
}

// Event names match what the Rust commands emit.
{
  const rust = ['whisper_engine', 'parakeet_engine']
    .map((m) => fs.readFileSync(path.join(path.dirname(modulePath), '..', '..', 'src-tauri', 'src', m, 'commands.rs'), 'utf8'))
    .join('\n');
  for (const events of SPEECH_MODEL_DOWNLOAD_EVENTS) {
    for (const name of [events.progress, events.complete, events.error, events.cancelled].filter(Boolean)) {
      assert.ok(rust.includes(`"${name}"`), `${name} is emitted by ${events.engine}_engine/commands.rs`);
    }
  }
}

console.log('speechModelDownload: all assertions passed');
