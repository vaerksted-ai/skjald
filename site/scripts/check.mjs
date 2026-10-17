// Checks for site/. Runs in CI with:  node --test site/scripts/check.mjs
// Node 20, no packages. Reads site/pages.json (the manifest) and the files it lists.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import {
  SITE_DIR, ORIGIN, GUIDES_START, GUIDES_END, UNLISTED_TYPES,
  loadManifest, validateManifest, alternatesFor, buildSitemap, buildLlms, pageFile, pageUrl, isLive,
} from './build.mjs';

// The one privacy sentence allowed anywhere (CPO line, verbatim).
const PRIVACY_LINE =
  'Skjald transcribes on your device by default. Your audio and text leave it only if you turn on Skjald Cloud or pick an outside AI provider. Cloud deletes results within 24 hours.';

// TEMPORARY. The en and da homes still carry banned claims until the structure task rewrites
// their wording. That task deletes these two entries in its PR (a test below fails if an entry
// is no longer needed, so it cannot be forgotten).
const CLAIMS_ALLOWLIST = ['index.html', 'da/index.html'];

// TEMPORARY. These pages have no canonical tag yet. The structure task adds them and deletes
// these entries in its PR (a test below fails if an entry is no longer needed).
const CANONICAL_ALLOWLIST = ['/privacy', '/support', '/changelog'];

// Banned claims with their da and sv forms. Matched case-insensitively on whole words.
const BANNED = [
  ['Used by', ['Used by', 'Brugt af', 'Använd av']],
  ['Webex', ['Webex']],
  ['Slack Huddles', ['Slack Huddles', 'Slack Huddle']],
  ['GDPR', ['GDPR']],
  ['EU only', ['EU only', 'kun EU', 'kun i EU', 'endast EU', 'endast inom EU', 'bara EU']],
  ['nothing leaves your device', ['nothing leaves your device', 'Intet forlader din enhed', 'Inget lämnar din enhet']],
  ['nothing is uploaded', ['nothing is uploaded', 'nothing uploaded', 'Intet bliver uploadet', 'intet uploadet', 'intet at uploade', 'Inget laddas upp', 'Inget uppladdat']],
  ['who spoke', ['who spoke', 'hvem der talte', 'vem som talade', 'vem som pratade']],
  ['Many languages', ['Many languages', 'Mange sprog', 'Många språk']],
  ['or the cloud', ['or the cloud', 'eller skyen', 'eller molnet']],
  ['Signed and notarized', ['Signed and notarized', 'Signed and notarised', 'Signeret og notariseret', 'Signerad och notariserad']],
].map(([name, forms]) => [
  name,
  new RegExp(
    forms.map((f) => `(?<![\\p{L}\\p{N}])${f.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/ /g, '\\s+')}(?![\\p{L}\\p{N}])`).join('|'),
    'iu',
  ),
]);
// "Apple silicon coming" in any wording, e.g. "an Apple silicon version is coming".
BANNED.push(['Apple silicon coming', /apple silicon[^.<]{0,60}(?<![\p{L}])(coming|kommer|på vej|på väg)(?![\p{L}])/iu]);

const manifest = loadManifest();
const pages = manifest.pages;
const byPath = new Map(pages.map((p) => [p.path, p]));
const byUrl = new Map(pages.map((p) => [pageUrl(p.path), p]));

const fileExists = (rel) => {
  try {
    return statSync(join(SITE_DIR, rel)).isFile();
  } catch {
    return false;
  }
};
const read = (rel) => readFileSync(join(SITE_DIR, rel), 'utf8');
const stripBlocks = (html, tags) =>
  tags.reduce((h, t) => h.replace(new RegExp(`<${t}\\b[\\s\\S]*?</${t}>`, 'gi'), ''), html);
const attrsOf = (tag) => {
  const o = {};
  for (const m of tag.matchAll(/([a-zA-Z_:][-\w:.]*)\s*=\s*(?:"([^"]*)"|'([^']*)')/g)) o[m[1].toLowerCase()] = m[2] ?? m[3];
  return o;
};
const tagsOf = (html, name) => [...html.matchAll(new RegExp(`<${name}\\b[^>]*>`, 'gi'))].map((m) => attrsOf(m[0]));
const normalize = (path) => path.replace(/index\.html$/, '').replace(/\.html$/, '');

// Pages that must exist as files: everything that is not just planned.
const present = pages.filter((p) => p.status !== 'draft');
const infos = new Map();
for (const p of present) {
  if (!fileExists(pageFile(p.path))) continue;
  const html = read(pageFile(p.path));
  const headHtml = (html.match(/<head\b[\s\S]*?<\/head>/i) || [''])[0];
  const bare = stripBlocks(html, ['script', 'style']);
  const metas = tagsOf(headHtml, 'meta');
  const robots = metas.find((a) => (a.name || '').toLowerCase() === 'robots');
  infos.set(p.path, {
    html,
    bare,
    file: pageFile(p.path),
    lang: (tagsOf(html.match(/<html\b[^>]*>/i)?.[0] || '', 'html')[0] || {}).lang,
    titles: (bare.match(/<title\b/gi) || []).length,
    h1s: (bare.match(/<h1\b/gi) || []).length,
    noindex: /noindex/i.test(robots?.content || ''),
    canonicals: tagsOf(headHtml, 'link').filter((a) => (a.rel || '').toLowerCase() === 'canonical').map((a) => a.href),
    alternates: tagsOf(headHtml, 'link')
      .filter((a) => (a.rel || '').toLowerCase() === 'alternate' && a.hreflang)
      .map((a) => ({ hreflang: a.hreflang, href: a.href })),
  });
}
const withFile = present.filter((p) => infos.has(p.path));

function linksOf(p) {
  const { bare } = infos.get(p.path);
  const out = [];
  for (const a of tagsOf(bare, 'a')) {
    const href = (a.href ?? '').trim();
    if (!href || /^(mailto:|tel:|javascript:|data:|#)/i.test(href)) continue;
    let u;
    try {
      u = new URL(href, pageUrl(p.path));
    } catch {
      out.push({ href, bad: true });
      continue;
    }
    if (u.origin !== ORIGIN) continue;
    out.push({ href, path: decodeURIComponent(u.pathname) });
  }
  return out;
}
const resolvesToFile = (path) =>
  path.endsWith('/')
    ? fileExists(path.slice(1) + 'index.html')
    : fileExists(path.slice(1)) || fileExists(path.slice(1) + '.html') || fileExists(path.slice(1) + '/index.html');

const hits = (text) => BANNED.filter(([, re]) => re.test(text)).map(([name]) => name);
const claimsScope = (rel) => stripBlocks(read(rel), ['style']);

test('pages.json is valid', () => {
  assert.deepEqual(validateManifest(manifest), []);
});

test('every html file under site/ is listed in the manifest', () => {
  const found = [];
  const walk = (dir) => {
    for (const name of readdirSync(join(SITE_DIR, dir))) {
      if (dir === '' && ['assets', 'scripts'].includes(name)) continue;
      const rel = dir ? `${dir}/${name}` : name;
      if (statSync(join(SITE_DIR, rel)).isDirectory()) walk(rel);
      else if (name.endsWith('.html')) found.push(rel);
    }
  };
  walk('');
  const listed = new Set(pages.map((p) => pageFile(p.path)));
  assert.deepEqual(found.filter((f) => !listed.has(f)), []);
});

for (const p of present) {
  test(`${p.path}: the page file exists`, () => {
    assert.ok(fileExists(pageFile(p.path)), `${pageFile(p.path)} is missing (status ${p.status})`);
  });
}

for (const p of withFile) {
  const i = infos.get(p.path);

  test(`${p.path}: exactly one title and one h1`, () => {
    assert.equal(i.titles, 1, `${i.titles} title tags`);
    assert.equal(i.h1s, 1, `${i.h1s} h1 tags`);
  });

  test(`${p.path}: html lang matches the manifest`, () => {
    assert.equal(i.lang, p.lang);
  });

  test(`${p.path}: robots and canonical`, () => {
    const mustBeNoindex = p.status !== 'live' || UNLISTED_TYPES.includes(p.type) || p.noindex === true;
    assert.equal(i.noindex, mustBeNoindex, mustBeNoindex ? 'must carry noindex' : 'must not carry noindex');
    if (mustBeNoindex) return;
    if (i.canonicals.length === 0 && CANONICAL_ALLOWLIST.includes(p.path)) return;
    assert.deepEqual(i.canonicals, [pageUrl(p.path)], 'canonical must be the page own absolute URL');
  });

  test(`${p.path}: hreflang`, () => {
    const key = (a) => `${a.hreflang}|${a.href}`;
    const expected = alternatesFor(p, pages).map(key).sort();
    const actual = i.alternates.map(key).sort();
    if (actual.length) {
      assert.ok(i.alternates.some((a) => a.hreflang === p.lang && a.href === pageUrl(p.path)), 'no self-reference');
    }
    for (const a of i.alternates) {
      if (a.hreflang === 'x-default') {
        assert.equal(p.type, 'home', 'x-default is only allowed on the home group');
        assert.equal(a.href, pageUrl('/'), 'x-default must point to the English home');
        continue;
      }
      const target = byUrl.get(a.href);
      assert.ok(target && isLive(target), `alternate ${a.href} is not a live manifest page`);
      assert.equal(target.lang, a.hreflang, `alternate ${a.href} has the wrong hreflang`);
      if (target !== p) {
        const back = infos.get(target.path);
        assert.ok(
          back && back.alternates.some((b) => b.hreflang === p.lang && b.href === pageUrl(p.path)),
          `${a.href} does not link back to ${pageUrl(p.path)} (pairs must be reciprocal)`,
        );
      }
    }
    assert.deepEqual(actual, expected, 'head alternates must equal the manifest group (and the sitemap)');
  });

  test(`${p.path}: internal links resolve to a file`, () => {
    const broken = [];
    for (const l of linksOf(p)) {
      if (l.bad) {
        broken.push(`${l.href} (not a valid URL)`);
        continue;
      }
      if (resolvesToFile(l.path)) continue;
      // The 404 page links to all three homes, including a Swedish home that is not built yet.
      const target = [...byPath.values()].find((q) => normalize(q.path) === normalize(l.path));
      if (p.type === 'error' && target && target.type === 'home' && target.status !== 'live') continue;
      broken.push(`${l.href} -> ${l.path}`);
    }
    assert.deepEqual(broken, []);
  });

  if (p.source === 'generated') {
    test(`${p.path}: every download and mailto link has data-cta`, () => {
      const bad = [];
      for (const a of tagsOf(i.bare, 'a')) {
        const href = (a.href ?? '').trim();
        const kind = /^mailto:/i.test(href) ? 'email' : /\.dmg(\?|#|$)/i.test(href) || /^https?:\/\/downloads\./i.test(href) ? 'download' : null;
        if (kind && a['data-cta'] !== kind) bad.push(`${href} needs data-cta="${kind}"`);
      }
      assert.deepEqual(bad, []);
    });
  }
}

for (const g of pages.filter((q) => isLive(q) && q.type === 'guide')) {
  test(`${g.path}: linked from its language home and hub`, () => {
    for (const type of ['home', 'hub']) {
      const src = pages.find((q) => q.type === type && q.lang === g.lang && isLive(q));
      assert.ok(src, `no live ${type} for ${g.lang}`);
      assert.ok(infos.has(src.path), `${src.path} has no file`);
      assert.ok(
        linksOf(src).some((l) => !l.bad && normalize(l.path) === normalize(g.path)),
        `${src.path} does not link to ${g.path}`,
      );
    }
  });
}

test('sitemap.xml equals the generated output (run: node site/scripts/build.mjs)', () => {
  assert.equal(read('sitemap.xml'), buildSitemap(manifest));
});

test('llms.txt equals the generated output (run: node site/scripts/build.mjs)', () => {
  assert.equal(read('llms.txt'), buildLlms(manifest));
});

test('llms.txt uses the approved privacy line and none of the dropped claims', () => {
  const llms = read('llms.txt');
  assert.ok(llms.includes(PRIVACY_LINE), 'privacy line must appear verbatim');
  assert.ok(llms.indexOf('> ') < llms.indexOf('## Key facts'), 'summary comes before key facts');
  assert.deepEqual(llms.match(/windows|linux|languages|iphone|ipad|apple watch|quality|kvalitet/gi) || [], []);
});

test('guides markers on the homes come as one start and one end, in that order', () => {
  for (const p of withFile.filter((q) => q.type === 'home')) {
    const { html } = infos.get(p.path);
    const starts = html.split(GUIDES_START).length - 1;
    const ends = html.split(GUIDES_END).length - 1;
    assert.equal(starts, ends, `${p.path}: unbalanced guides markers`);
    assert.ok(starts <= 1, `${p.path}: more than one guides block`);
    if (starts) assert.ok(html.indexOf(GUIDES_START) < html.indexOf(GUIDES_END), `${p.path}: end marker before start marker`);
  }
});

test('404.html is a plain noindex page that links to the en, da and sv homes', () => {
  const p = byPath.get('/404.html');
  assert.ok(p && infos.has(p.path), '404.html must be in the manifest and exist');
  const i = infos.get(p.path);
  assert.ok(i.noindex, 'must carry noindex');
  assert.ok(!/<(img|script|link)\b/i.test(stripBlocks(i.html, ['style'])), 'must be self-contained: inline style only');
  const targets = linksOf(p).map((l) => normalize(l.path));
  for (const home of pages.filter((q) => q.type === 'home')) {
    assert.ok(targets.includes(normalize(home.path)), `must link to ${home.path}`);
  }
});

test('claims linter: no banned claim on any page or in llms.txt', () => {
  const failures = [];
  const files = withFile.map((p) => infos.get(p.path).file).concat('llms.txt');
  for (const rel of files) {
    if (CLAIMS_ALLOWLIST.includes(rel)) continue;
    const found = hits(claimsScope(rel));
    if (found.length) failures.push(`${rel}: ${found.join(', ')}`);
  }
  assert.deepEqual(failures, []);
});

test('claims allowlist: every entry is still needed (delete entries once the wording is fixed)', () => {
  for (const rel of CLAIMS_ALLOWLIST) {
    assert.ok(hits(claimsScope(rel)).length > 0, `${rel} has no banned claim left, remove it from CLAIMS_ALLOWLIST`);
  }
});

test('canonical allowlist: every entry is still needed (delete entries once the tag is added)', () => {
  for (const path of CANONICAL_ALLOWLIST) {
    const i = infos.get(path);
    assert.ok(i && i.canonicals.length === 0, `${path} now has a canonical, remove it from CANONICAL_ALLOWLIST`);
  }
});
