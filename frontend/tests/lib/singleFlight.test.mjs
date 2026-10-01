// One post-stop run at a time (src/lib/singleFlight.ts). Run: node tests/lib/singleFlight.test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import ts from 'typescript';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const modulePath = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'src', 'lib', 'singleFlight.ts');
const require = createRequire(import.meta.url);

function loadTsModule(filePath) {
  const compiled = ts.transpileModule(fs.readFileSync(filePath, 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
  }).outputText;
  const module = { exports: {} };
  new Function('exports', 'module', 'require', compiled)(module.exports, module, require);
  return module.exports;
}

const { createSingleFlight } = loadTsModule(modulePath);

/** A run that finishes when `finish()` is called. */
function controllable() {
  let finish;
  let fail;
  const promise = new Promise((resolve, reject) => {
    finish = resolve;
    fail = reject;
  });
  return { promise, finish, fail };
}

// A second caller, with its own `start`, joins the run in flight instead of starting one.
{
  const gate = createSingleFlight();
  const first = controllable();
  let secondStarted = false;

  const a = gate(() => first.promise);
  const b = gate(() => {
    secondStarted = true;
    return Promise.resolve('never');
  });

  assert.equal(a, b, 'the second caller gets the run already in flight');
  assert.equal(secondStarted, false, 'the second start is never called');

  first.finish('saved');
  assert.equal(await a, 'saved');
  assert.equal(await b, 'saved');
}

// Once a run has finished, the next call starts a fresh one.
{
  const gate = createSingleFlight();
  let runs = 0;
  const start = async () => ++runs;

  assert.equal(await gate(start), 1);
  assert.equal(await gate(start), 2);
}

// A failed run releases the gate too, and its callers see the failure.
{
  const gate = createSingleFlight();
  const failing = controllable();

  const a = gate(() => failing.promise);
  const b = gate(() => Promise.resolve('unused'));
  failing.fail(new Error('save failed'));

  await assert.rejects(a, /save failed/);
  await assert.rejects(b, /save failed/);
  assert.equal(await gate(() => Promise.resolve('recovered')), 'recovered');
}

// Separate gates do not affect each other.
{
  const one = createSingleFlight();
  const two = createSingleFlight();
  const held = controllable();

  one(() => held.promise);
  assert.equal(await two(() => Promise.resolve('independent')), 'independent');
  held.finish();
}

console.log('singleFlight: all assertions passed');
