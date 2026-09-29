// Home timeline builder (src/lib/timeline.ts). Run: node tests/lib/timeline.test.mjs
process.env.TZ = 'UTC';

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import ts from 'typescript';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const modulePath = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..', 'src', 'lib', 'timeline.ts');
const require = createRequire(import.meta.url);

function loadTsModule(filePath) {
  const compiled = ts.transpileModule(fs.readFileSync(filePath, 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
  }).outputText;
  const module = { exports: {} };
  // Same realm (not vm), so Date objects are the test's own.
  new Function('exports', 'module', 'require', compiled)(module.exports, module, require);
  return module.exports;
}

const { buildTimeline, formatStartsIn, sessionMeta, suggestTag, monthCountLabel } = loadTsModule(modulePath);

const now = new Date('2026-07-28T14:52:00Z');
const session = (id, startedAt, extra = {}) => ({ id, title: id, startedAt, languages: [], ...extra });

const sessions = [
  // Ended 14:18, over 15 minutes before "now", so it sits under Today, not Just now.
  session('a', '2026-07-28T13:30:00Z', { duration: 2880, languages: ['da', 'en'], tag: 'Roadmap', status: 'sent' }),
  session('b', '2026-07-28T09:30:00Z', { duration: 3720, tag: 'Bergman', status: 'sent' }),
  session('c', '2026-07-27T08:45:00Z', { duration: 840, tag: 'Werkstatt' }),
  session('d', '2026-07-24T11:00:00Z', { tag: 'Bergman' }),
  session('e', '2026-07-17T14:00:00Z', { tag: 'Roadmap' }),
  session('f', '2026-07-09T08:45:00Z', { tag: 'Werkstatt' }),
  session('g', '2026-06-26T10:15:00Z', { tag: 'Bergman' }),
];
const upcoming = [
  { key: 'u1', title: 'Bergman-kontrakt, salle 2', start: new Date('2026-07-28T16:30:00Z'), location: 'Room 2', tag: 'Bergman' },
  { key: 'u2', title: 'Tomorrow', start: new Date('2026-07-29T09:00:00Z') },
  { key: 'u3', title: 'Already started', start: new Date('2026-07-28T14:00:00Z') },
];

const describe = (items) =>
  items.map((i) => {
    switch (i.kind) {
      case 'day': return `day:${i.label}`;
      case 'now': return `now:${i.label}`;
      case 'month': return `month:${i.label}:${i.count}${i.folded ? ':folded' : ''}`;
      case 'upcoming': return `up:${i.event.title}`;
      case 'session': return `s:${i.session.id}`;
    }
  });

// Full timeline: upcoming above the now line, days this week, months after.
assert.deepEqual(describe(buildTimeline({ sessions, upcoming, now, tagFilter: null, foldedMonths: [] })), [
  'day:Today', 'up:Bergman-kontrakt, salle 2', 'now:Now · 14:52',
  's:a', 's:b',
  'day:Yesterday', 's:c',
  'day:24 July', 's:d',
  'month:July:2', 'day:17 July', 's:e', 'day:9 July', 's:f',
  'month:June:1', 'day:26 June', 's:g',
]);

// Meta lines.
const full = buildTimeline({ sessions, upcoming, now, tagFilter: null, foldedMonths: [] });
assert.equal(full.find((i) => i.kind === 'upcoming').meta, '16:30 · Room 2 · in 1 h 38 · Bergman');
assert.equal(
  sessionMeta({ ...sessions[0], startedAt: '2026-07-28T14:02:00Z' }),
  '14:02 · 48 min · DA, EN · Roadmap · Sent',
);
assert.equal(sessionMeta(sessions[3]), '11:00 · Bergman');

// A folded month keeps its header and count, hides its rows.
assert.deepEqual(
  describe(buildTimeline({ sessions, upcoming, now, tagFilter: null, foldedMonths: ['2026-07'] })).slice(-6),
  ['day:24 July', 's:d', 'month:July:2:folded', 'month:June:1', 'day:26 June', 's:g'],
);

// Tag filter applies to upcoming rows and sessions, case-insensitively; counts follow it.
assert.deepEqual(describe(buildTimeline({ sessions, upcoming, now, tagFilter: 'bergman', foldedMonths: [] })), [
  'day:Today', 'up:Bergman-kontrakt, salle 2', 'now:Now · 14:52', 's:b', 'day:24 July', 's:d',
  'month:June:1', 'day:26 June', 's:g',
]);
// Without upcoming rows the now line leads and today's sessions get their own header.
assert.deepEqual(describe(buildTimeline({ sessions, upcoming, now, tagFilter: 'Roadmap', foldedMonths: [] })), [
  'now:Now · 14:52', 'day:Today', 's:a', 'month:July:1', 'day:17 July', 's:e',
]);

// A session that just ended is headed "Just now".
const justEnded = session('j', '2026-07-28T14:00:00Z', { endedAt: '2026-07-28T14:45:00Z', status: 'writing' });
assert.deepEqual(describe(buildTimeline({ sessions: [justEnded, ...sessions], upcoming: [], now, tagFilter: null, foldedMonths: [] })).slice(0, 4), [
  'now:Now · 14:52', 'day:Just now', 's:j', 'day:Today',
]);

assert.equal(formatStartsIn(new Date('2026-07-28T15:30:00Z'), now), 'in 38 min');
assert.equal(formatStartsIn(new Date('2026-07-28T16:30:00Z'), now), 'in 1 h 38');
assert.equal(formatStartsIn(new Date('2026-07-28T15:57:00Z'), now), 'in 1 h 05');
assert.equal(formatStartsIn(new Date('2026-07-28T16:52:00Z'), now), 'in 2 h');

assert.equal(suggestTag('Bergman-kontrakt, salle 2', [], ['Roadmap', 'Bergman']), 'Bergman');
assert.equal(suggestTag('Roadmapping', [], ['Roadmap']), null);
assert.equal(suggestTag('Sync', ['Jonas', 'bergman'], ['Bergman']), 'Bergman');

assert.equal(monthCountLabel(11, false), '11 sessions');
assert.equal(monthCountLabel(1, true), '1 session · folded');

console.log('timeline: all assertions passed');
