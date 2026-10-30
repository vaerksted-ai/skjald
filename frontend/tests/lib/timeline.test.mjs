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

const { buildTimeline, rowWhen, sessionMeta } = loadTsModule(modulePath);

const now = new Date('2026-07-28T14:52:00Z'); // a Tuesday
const session = (id, startedAt, extra = {}) => ({ id, title: id, startedAt, languages: [], ...extra });

const sessions = [
  session('a', '2026-07-28T13:30:00Z', { duration: 2880, languages: ['da', 'en'], tag: 'Roadmap', status: 'sent' }),
  session('b', '2026-07-28T09:30:00Z', { status: 'partial' }),
  session('c', '2026-07-27T08:45:00Z'),
  session('d', '2026-07-24T11:00:00Z'),
  session('e', '2026-07-17T14:00:00Z'),
  session('f', '2026-07-09T08:45:00Z'),
  session('g', '2026-06-26T10:15:00Z'),
  session('h', '2026-05-02T10:15:00Z'),
  session('i', '2026-04-11T10:15:00Z'),
  session('j', '2026-01-03T10:15:00Z'),
];
const upcoming = [
  { key: 'u1', title: 'Bergman kickoff', start: new Date('2026-07-28T16:30:00Z') },
  { key: 'u2', title: 'Standup', start: new Date('2026-07-28T15:04:00Z') },
  { key: 'u3', title: 'Tomorrow', start: new Date('2026-07-29T09:00:00Z') },
  { key: 'u4', title: 'Already started', start: new Date('2026-07-28T14:00:00Z') },
];

const describe = (items) =>
  items.map((i) => {
    switch (i.kind) {
      case 'group': return `group:${i.label}:${i.count}${i.folded ? ':folded' : ''}`;
      case 'upcoming': return `up:${i.event.title}${i.soon ? ':soon' : ''}`;
      case 'session': return `s:${i.session.id}`;
    }
  });

// Yesterday and Last week open; months and Earlier folded on first paint, with counts.
// Upcoming events sit under Today, earliest first; only the one within 15 minutes is "soon".
// Tomorrow's meetings follow under "Coming up".
assert.deepEqual(describe(buildTimeline({ sessions, upcoming, now, unfolded: [] })), [
  'group:Today:null', 'up:Standup:soon', 'up:Bergman kickoff', 's:a', 's:b',
  'group:Coming up:null', 'up:Tomorrow',
  'group:Yesterday:1', 's:c',
  'group:Last week:1', 's:d',
  'group:July:2:folded',
  'group:June:1:folded',
  'group:May:1:folded',
  'group:Earlier:2:folded',
]);

// Opening a group shows its rows; the others stay folded.
assert.deepEqual(describe(buildTimeline({ sessions, upcoming: [], now, unfolded: ['2026-07', 'earlier'] })).slice(-8), [
  'group:July:2', 's:e', 's:f', 'group:June:1:folded', 'group:May:1:folded', 'group:Earlier:2', 's:i', 's:j',
]);

// Nothing today: no Today header.
assert.deepEqual(describe(buildTimeline({ sessions: sessions.slice(2, 4), upcoming: [], now, unfolded: [] })), [
  'group:Yesterday:1', 's:c', 'group:Last week:1', 's:d',
]);
// Upcoming alone still opens Today.
assert.deepEqual(describe(buildTimeline({ sessions: [], upcoming, now, unfolded: [] })), [
  'group:Today:null', 'up:Standup:soon', 'up:Bergman kickoff',
  'group:Coming up:null', 'up:Tomorrow',
]);

// Rows: the unfinished flag and the right-aligned date.
const rows = buildTimeline({ sessions, upcoming: [], now, unfolded: ['2026-07', 'earlier'] }).filter((i) => i.kind === 'session');
const row = (id) => rows.find((r) => r.session.id === id);
assert.equal(row('b').unfinished, true);
assert.equal(row('a').unfinished, false);
assert.equal(row('a').when, '13:30');
assert.equal(row('c').when, 'Mon 08:45');
assert.equal(row('d').when, 'Fri 11:00');
assert.equal(row('e').when, '17 Jul');
assert.equal(rowWhen(new Date('2025-12-30T10:00:00Z'), now), '30 Dec 2025');
// Past and upcoming share one format: weekday + time within a week, the day beyond it.
assert.equal(rowWhen(new Date('2026-07-31T09:00:00Z'), now), 'Fri 09:00');
assert.equal(rowWhen(new Date('2026-08-06T09:00:00Z'), now), '6 Aug 09:00');

assert.equal(sessionMeta(sessions[0]), '13:30 · 48 min · DA, EN · Roadmap · Sent');

console.log('timeline: all assertions passed');

// Meetings on later days are listed under "Coming up", the next four only, right after Today.
{
  const later = (key, iso) => ({ key, title: key, start: new Date(iso) });
  const tomorrow = [
    later('t1', '2026-07-29T08:00:00Z'),
    later('t2', '2026-07-29T10:00:00Z'),
    later('t3', '2026-07-30T09:00:00Z'),
    later('t4', '2026-07-30T13:00:00Z'),
    later('t5', '2026-07-31T09:00:00Z'),
  ];
  const items = buildTimeline({ sessions: [], upcoming: tomorrow, now, unfolded: [] });
  assert.deepEqual(
    items.map((i) => (i.kind === 'group' ? `# ${i.label}` : i.kind === 'upcoming' ? `${i.time} ${i.event.title}` : i.key)),
    ['# Coming up', 'Wed 08:00 t1', 'Wed 10:00 t2', 'Thu 09:00 t3', 'Thu 13:00 t4'],
  );
  const withToday = buildTimeline({ sessions: sessions.slice(0, 1), upcoming: tomorrow, now, unfolded: [] });
  const labels = withToday.filter((i) => i.kind === 'group').map((i) => i.label);
  assert.deepEqual(labels.slice(0, 2), ['Today', 'Coming up']);
  assert.ok(withToday.filter((i) => i.kind === 'upcoming').every((i) => !i.soon));
  console.log('coming up ok');
}

// An event that started a minute ago and is still running stays in Today with its Record pill;
// one that is over does not.
{
  const running = { key: 'r', title: 'Running', start: new Date(now.getTime() - 60_000), end: new Date(now.getTime() + 30 * 60_000) };
  const over = { key: 'o', title: 'Over', start: new Date(now.getTime() - 3_600_000), end: new Date(now.getTime() - 60_000) };
  const rows = buildTimeline({ sessions: [], upcoming: [running, over], now, unfolded: [] }).filter((i) => i.kind === 'upcoming');
  assert.deepEqual(rows.map((i) => `${i.event.title}:${i.soon}`), ['Running:true']);
}
