// Checks for site/. Runs in CI with:  node --test site/scripts/check.mjs
// Node 20, no packages. Reads site/pages.json (the manifest) and the files it lists.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import {
  SITE_DIR, ORIGIN, GUIDES_START, GUIDES_END, UNLISTED_TYPES,
  loadManifest, validateManifest, alternatesFor, buildSitemap, buildLlms, pageFile, pageUrl, isLive,
  isNoindex, liveGuides, langLinks, homeOf,
} from './build.mjs';
import { generatedFiles, homeFiles } from './render.mjs';

// The one privacy sentence allowed anywhere (CPO line, verbatim).
const PRIVACY_LINE =
  'Skjald transcribes on your device by default. Your audio and text leave it only if you turn on Skjald Cloud. On Mac you can also pick an outside AI provider, which receives the text you select, not the audio. Cloud deletes results within 24 hours.';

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
    const mustBeNoindex = isNoindex(p, pages);
    assert.equal(i.noindex, mustBeNoindex, mustBeNoindex ? 'must carry noindex' : 'must not carry noindex');
    if (mustBeNoindex) return;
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

for (const g of generatedFiles(manifest)) {
  test(`${g.path}: the page file equals the generated output (run: node site/scripts/build.mjs)`, () => {
    assert.equal(read(g.file), g.html);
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

test('each home repeats the App Store button after How it compares, as in the hero', () => {
  for (const p of withFile.filter((q) => q.type === 'home')) {
    const { bare } = infos.get(p.path);
    const buttons = [...bare.matchAll(/<a class="btn"[^>]*data-cta="([^"]+)"[^>]*>([^<]+)<\/a>/g)].map((m) => ({
      cta: m[1], text: m[2], href: attrsOf(m[0]).href, at: m.index,
    }));
    const hero = buttons.find((b) => b.cta === 'app_store_dk');
    assert.ok(hero, `${p.path}: hero App Store button missing`);
    const compare = buttons.filter((b) => b.cta === 'app_store_dk_compare');
    assert.equal(compare.length, 1, `${p.path}: needs one App Store button after How it compares`);
    assert.equal(compare[0].text, hero.text, `${p.path}: compare button label must match the hero`);
    assert.equal(compare[0].href, hero.href, `${p.path}: compare button link must match the hero`);
    const from = bare.indexOf('data-section="compare"');
    const to = bare.indexOf('data-section="proof"');
    assert.ok(from < compare[0].at && compare[0].at < to, `${p.path}: the button must sit in How it compares`);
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
    const found = hits(claimsScope(rel));
    if (found.length) failures.push(`${rel}: ${found.join(', ')}`);
  }
  assert.deepEqual(failures, []);
});

// Header toggle and footer: same links on every page that has them, in the IA spec order.
const hubPath = (lang) => pages.find((q) => q.type === 'hub' && q.lang === lang).path;
const hrefsIn = (html, re) => tagsOf((html.match(re) || [''])[0], 'a');
for (const p of withFile.filter((q) => ['home', 'hub', 'guide'].includes(q.type))) {
  const { html } = infos.get(p.path);
  const resolve = (href) => new URL(href, pageUrl(p.path)).pathname;

  test(`${p.path}: footer has Guides first, the shared links, and a language switcher`, () => {
    const links = hrefsIn(html, /<nav aria-label="Footer"[\s\S]*?<\/nav>/i).map((a) => a.href);
    // Footer and legal links are absolute (app landing template rules), so a page copied to
    // another host still points at the live site.
    const expected = [`${ORIGIN}${hubPath(p.lang)}`, `${ORIGIN}/compare/`, `${ORIGIN}/changelog`, `${ORIGIN}/privacy`, `${ORIGIN}/support`, 'https://vaerksted.ai'];
    assert.deepEqual(links, expected);
  });

  test(`${p.path}: language switcher and header toggle list en, da, sv and resolve to a real page`, () => {
    const want = langLinks(p, pages);
    for (const [name, re] of [['footer', /<nav aria-label="Language"[\s\S]*?<\/nav>/i], ['header', /<div[^>]*>(?:<a [^>]*hreflang[^>]*>(?:EN|DA|SV)<\/a>){3}<\/div>/]]) {
      const got = hrefsIn(html, re);
      assert.deepEqual(got.map((a) => a.hreflang), want.map((l) => l.lang), `${name} languages`);
      assert.deepEqual(got.map((a) => resolve(a.href)), want.map((l) => l.href), `${name} targets`);
      assert.deepEqual(got.filter((a) => 'aria-current' in a).map((a) => a.hreflang), [p.lang], `${name} aria-current`);
      for (const l of want) assert.ok(resolvesToFile(l.href), `${l.href} does not resolve to a file`);
    }
  });
}

test('a hub is noindex and out of the sitemap until its language has a live guide', () => {
  const sitemap = read('sitemap.xml');
  for (const h of pages.filter((q) => q.type === 'hub')) {
    const has = liveGuides(pages, h.lang).length > 0;
    assert.equal(isNoindex(h, pages), !has, `${h.path} noindex`);
    assert.equal(sitemap.includes(`<loc>${pageUrl(h.path)}</loc>`), has, `${h.path} in sitemap`);
    assert.ok(fileExists(pageFile(h.path)), `${h.path} must exist`);
  }
});

test('every live guide has its copy file, so the generator renders it', () => {
  const rendered = new Set(generatedFiles(manifest).map((f) => f.path));
  for (const g of pages.filter((q) => isLive(q) && q.type === 'guide')) {
    assert.ok(rendered.has(g.path), `${g.path} is live but the generator did not render it (missing scripts/content copy file?)`);
  }
});

for (const f of homeFiles(manifest)) {
  test(`${f.path}: the guides block equals the generated output (run: node site/scripts/build.mjs)`, () => {
    assert.equal(read(f.file), f.html);
  });
}

test('the one contact address is used, and the dead vaerksted.com address appears nowhere in site/', () => {
  const found = [];
  const walk = (dir) => {
    for (const name of readdirSync(join(SITE_DIR, dir))) {
      const rel = dir ? `${dir}/${name}` : name;
      if (statSync(join(SITE_DIR, rel)).isDirectory()) walk(rel);
      else if (/\.(html|txt|xml|json)$/.test(name) && /vaerksted\.com/i.test(read(rel))) found.push(rel);
    }
  };
  walk('');
  assert.deepEqual(found, []);
  assert.ok(read('support.html').includes(manifest.contact), 'support page must show the manifest contact');
  assert.ok(read('privacy.html').includes(manifest.contact), 'privacy page must show the manifest contact');
});

test('fonts are self-hosted: no page or script points at Google Fonts, and every font file in fonts.css exists', () => {
  const found = [];
  const walk = (dir) => {
    for (const name of readdirSync(join(SITE_DIR, dir))) {
      const rel = dir ? `${dir}/${name}` : name;
      if (statSync(join(SITE_DIR, rel)).isDirectory()) walk(rel);
      else if (/\.(html|css|mjs)$/.test(name) && /fonts\.(googleapis|gstatic)\.com/i.test(read(rel))) found.push(rel);
    }
  };
  walk('');
  assert.deepEqual(found, []);
  const files = [...read('assets/fonts.css').matchAll(/url\(\/assets\/([^)]+)\)/g)].map((m) => m[1]);
  assert.equal(files.length, 4);
  for (const f of files) assert.ok(statSync(join(SITE_DIR, 'assets', f)).size > 10000, `${f} is missing or empty`);
});

// The real screenshots are cropped by object-position inside a frame. A fixed pixel height changed
// which slice showed as the column grew (found in review at 768 wide, 14 Dec 2026), so each frame
// takes its crop's own shape instead. These fractions are the screenshot map in
// skjald-landing-copy-v4.json; both source files are 804 by 1748.
test('picture frames take their crop shape, so the same slice shows at every width', () => {
  const SRC_W = 804;
  const SRC_H = 1748;
  const CROPS = {
    '.visual .pic img': [0.03, 0.99],
    // the three step pictures are their own 750 by 1143 files, one frame for all (15 Dec 2026)
    '.steps li .pic img': [0, 1, 750, 1143],
    // the three What you get pictures are their own 804 by 640 files, one frame for all (15 Dec 2026)
    '.levels li .pic img': [0, 1, 804, 640],
  };
  const decls = (body) => {
    const o = {};
    for (const d of body.split(';')) {
      const i = d.indexOf(':');
      if (i > 0) o[d.slice(0, i).trim().toLowerCase()] = d.slice(i + 1).trim();
    }
    return o;
  };
  const rules = new Map();
  const css = read('assets/landing.css').replace(/\/\*[\s\S]*?\*\//g, '');
  for (const m of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    for (const sel of m[1].split(',').map((s) => s.trim())) {
      rules.set(sel, { ...(rules.get(sel) || {}), ...decls(m[2]) });
    }
  }
  // A picture frame never sets a pixel height: that is what shifted the slice with the column.
  for (const [sel, d] of rules) {
    if (/\bpic img$/.test(sel) && d.height && /px$/.test(d.height)) {
      assert.fail(`${sel} sets height: ${d.height}; give the frame its crop's aspect-ratio instead`);
    }
    if (/\bpic img$/.test(sel) && d['object-fit'] === 'cover') {
      assert.ok(d['aspect-ratio'], `${sel} crops with object-fit but sets no aspect-ratio`);
    }
  }
  // The frame is capped at one width for every phone shot; without a width it collapses to the image.
  for (const sel of ['.steps .pic', '.levels .pic']) {
    const d = rules.get(sel) || {};
    assert.ok(d.width && d['max-width'], `${sel} needs both a width and a max-width`);
  }
  for (const [sel, [top, bottom, w = SRC_W, hh = SRC_H]] of Object.entries(CROPS)) {
    const d = rules.get(sel) || {};
    const h = bottom - top;
    const wantAspect = w / (h * hh);
    const wantY = h === 1 ? 0 : top / (1 - h);
    const gotAspect = d['aspect-ratio'].split('/').reduce((a, b) => Number(a) / Number(b));
    assert.ok(
      Math.abs(gotAspect / wantAspect - 1) < 0.005,
      `${sel} aspect-ratio ${d['aspect-ratio']} is not the crop's shape ${wantAspect.toFixed(4)}`,
    );
    const gotY = Number(d['object-position'].split(/\s+/)[1].replace('%', ''));
    assert.ok(
      Math.abs(gotY - wantY * 100) < 0.3,
      `${sel} object-position y ${gotY}% should be ${(wantY * 100).toFixed(1)}% for the crop ${top} to ${bottom}`,
    );
  }
});
