// Generates site/sitemap.xml, site/llms.txt and the generated pages from site/pages.json.
//   node site/scripts/build.mjs
// Node 20, no packages. The output is committed; never edit it by hand.
// check.mjs imports the functions below and compares them with the committed files.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { generatedFiles, homeFiles } from './render.mjs';

export const SITE_DIR = join(dirname(fileURLToPath(import.meta.url)), '..');
export const ORIGIN = 'https://skjald.app';

// Marker contract for the guides block on the three homes. The block sits between these two
// comments; the generator rewrites only what is between them, and leaves them empty at zero guides.
export const GUIDES_START = '<!-- guides:start -->';
export const GUIDES_END = '<!-- guides:end -->';

export const LANGS = ['en', 'da', 'sv'];
export const STATUSES = ['draft', 'review', 'live'];
export const SOURCES = ['static', 'generated'];
export const TYPES = ['home', 'guide', 'hub', 'compare', 'privacy', 'terms', 'support', 'changelog', 'thanks', 'error'];
// Never listed in the sitemap or llms.txt.
export const UNLISTED_TYPES = ['thanks', 'error'];
// One English copy shared by all languages, listed under "Shared" in llms.txt.
export const SHARED_TYPES = ['privacy', 'terms', 'support', 'changelog'];

export const LANG_NAMES = { en: 'English', da: 'Dansk', sv: 'Svenska' };
const REQUIRED_KEYS = [
  'path', 'lang', 'type', 'source', 'title', 'description', 'target_term', 'status',
  'native_review', 'claims_checked', 'related', 'featured', 'lastmod',
];
const DATE = /^\d{4}-\d{2}-\d{2}$/;

export function loadManifest() {
  return JSON.parse(readFileSync(join(SITE_DIR, 'pages.json'), 'utf8'));
}

export const pageUrl = (path) => ORIGIN + path;

// '/' -> index.html, '/da/' -> da/index.html, '/privacy' -> privacy.html, '/404.html' -> 404.html
export function pageFile(path) {
  if (path.endsWith('/')) return path.slice(1) + 'index.html';
  if (path.endsWith('.html')) return path.slice(1);
  return path.slice(1) + '.html';
}

export const isLive = (p) => p.status === 'live';
export const homeOf = (lang) => (lang === 'en' ? '/' : `/${lang}/`);
// Live guides in one language, featured first, then manifest order. Hubs and homes list these.
export const liveGuides = (pages, lang) => {
  const g = pages.filter((q) => q.type === 'guide' && q.lang === lang && isLive(q));
  return [...g.filter((q) => q.featured), ...g.filter((q) => !q.featured)];
};
// A hub with no live guide is noindex and stays out of the sitemap; it flips on the day its first guide is live.
export const isNoindex = (p, pages) =>
  !isLive(p) || UNLISTED_TYPES.includes(p.type) || p.noindex === true || (p.type === 'hub' && !liveGuides(pages, p.lang).length);
export const isIndexable = (p, pages) => !isNoindex(p, pages);

// The three language links for a page: its live twin, else that language's home. Never a missing page.
export function langLinks(p, pages) {
  return LANGS.map((lang) => {
    if (lang === p.lang) return { lang, name: LANG_NAMES[lang], href: p.path, current: true };
    const twin = p.twin && pages.find((q) => q.path === p.twin && q.lang === lang && isLive(q));
    return { lang, name: LANG_NAMES[lang], href: twin ? twin.path : homeOf(lang), current: false };
  });
}

export function validateManifest(m) {
  const errors = [];
  const err = (s) => errors.push(s);
  if (!m || typeof m !== 'object') return ['manifest is not an object'];
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(m.contact || '')) err('contact must be one email address');
  if (!m.llms || !m.llms.summary || !Array.isArray(m.llms.key_facts)) err('llms needs summary and key_facts');
  if (!Array.isArray(m.pages)) return [...errors, 'pages must be an array'];

  const byPath = new Map();
  for (const p of m.pages) {
    if (typeof p.path !== 'string' || !p.path.startsWith('/')) {
      err(`${p.path}: path must start with /`);
      continue;
    }
    if (byPath.has(p.path)) {
      err(`${p.path}: duplicate path`);
      continue;
    }
    byPath.set(p.path, p);
    for (const k of REQUIRED_KEYS) if (!(k in p)) err(`${p.path}: missing field ${k}`);
    if (!LANGS.includes(p.lang)) err(`${p.path}: lang must be one of ${LANGS}`);
    if (!TYPES.includes(p.type)) err(`${p.path}: type must be one of ${TYPES}`);
    if (!SOURCES.includes(p.source)) err(`${p.path}: source must be one of ${SOURCES}`);
    if (!STATUSES.includes(p.status)) err(`${p.path}: status must be one of ${STATUSES}`);
    if (!['', 'agent read'].includes(p.native_review)) err(`${p.path}: native_review must be "agent read" or empty`);
    if (typeof p.claims_checked !== 'boolean') err(`${p.path}: claims_checked must be true or false`);
    if (typeof p.featured !== 'boolean') err(`${p.path}: featured must be true or false`);
    if (p.lastmod && !DATE.test(p.lastmod)) err(`${p.path}: lastmod must be YYYY-MM-DD`);
  }

  for (const p of m.pages) {
    if (!byPath.has(p.path) || byPath.get(p.path) !== p) continue;
    const related = Array.isArray(p.related) ? p.related : [];
    if (!Array.isArray(p.related) || related.length > 2) err(`${p.path}: related must list 0 to 2 paths`);
    for (const r of related) {
      if (r === p.path || !byPath.has(r)) err(`${p.path}: related ${r} is not another manifest page`);
    }
    if (p.type === 'guide' && (related.length < 1 || related.length > 2)) err(`${p.path}: a guide needs 1 or 2 related paths`);
    // Optional: live guides in another language that this guide also links to in its "more" list (0 to 3 paths).
    if (p.also !== undefined) {
      if (!Array.isArray(p.also) || p.also.length > 3) err(`${p.path}: also must list 0 to 3 paths`);
      else {
        for (const r of p.also) {
          const t = byPath.get(r);
          if (!t || t.type !== 'guide' || t.lang === p.lang || !isLive(t)) err(`${p.path}: also ${r} must be a live guide in another language`);
        }
      }
    }
    if (p.twin !== undefined) {
      const t = byPath.get(p.twin);
      if (!t) err(`${p.path}: twin ${p.twin} is not a manifest page`);
      else if (t.twin !== p.path) err(`${p.path}: twin ${p.twin} does not point back (pairs must be reciprocal)`);
      else if (t.lang === p.lang) err(`${p.path}: twin ${p.twin} has the same language`);
    }
    if (isLive(p)) {
      for (const k of ['title', 'description', 'target_term', 'lastmod']) if (!p[k]) err(`${p.path}: a live page needs ${k}`);
      if (p.type === 'guide') {
        if (p.claims_checked !== true) err(`${p.path}: a live guide needs claims_checked true`);
        if (p.lang !== 'en' && p.native_review !== 'agent read') err(`${p.path}: a live da or sv guide needs native_review "agent read"`);
      }
    }
  }
  return errors;
}

// The hreflang group a page belongs to, from the manifest alone. Only live pages join.
export function alternatesFor(p, pages) {
  if (!isLive(p)) return [];
  let group = [];
  let xDefault = null;
  if (p.type === 'home') {
    group = pages.filter((q) => q.type === 'home' && isLive(q));
    const en = group.find((q) => q.lang === 'en');
    xDefault = en ? en.path : null;
  } else if (p.type === 'compare') {
    const all = pages.filter((q) => q.type === 'compare');
    if (all.length > 1 && all.every(isLive)) group = all;
  } else if (p.twin) {
    const t = pages.find((q) => q.path === p.twin);
    if (t && isLive(t)) group = [p, t];
  }
  if (group.length < 2) return [];
  const out = [...group]
    .sort((a, b) => LANGS.indexOf(a.lang) - LANGS.indexOf(b.lang))
    .map((q) => ({ hreflang: q.lang, href: pageUrl(q.path) }));
  if (xDefault) out.push({ hreflang: 'x-default', href: pageUrl(xDefault) });
  return out;
}

const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

export function buildSitemap(m) {
  const lines = [
    '<?xml version="1.0" encoding="UTF-8"?>',
    '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">',
  ];
  for (const p of m.pages.filter((q) => isIndexable(q, m.pages))) {
    const alternates = alternatesFor(p, m.pages)
      .map((a) => `<xhtml:link rel="alternate" hreflang="${a.hreflang}" href="${esc(a.href)}"/>`)
      .join('');
    lines.push(`<url><loc>${esc(pageUrl(p.path))}</loc><lastmod>${p.lastmod}</lastmod>${alternates}</url>`);
  }
  lines.push('</urlset>', '');
  return lines.join('\n');
}

export function buildLlms(m) {
  const out = ['# Skjald', '', `> ${m.llms.summary}`, '', '## Key facts', ...m.llms.key_facts.map((f) => `- ${f}`), ''];
  const listed = m.pages.filter((q) => isIndexable(q, m.pages));
  // Hub order: featured first, then manifest order.
  const ordered = [...listed.filter((p) => p.featured), ...listed.filter((p) => !p.featured)];
  const sections = [
    ['English', (p) => p.lang === 'en' && !SHARED_TYPES.includes(p.type)],
    [LANG_NAMES.da, (p) => p.lang === 'da' && !SHARED_TYPES.includes(p.type)],
    [LANG_NAMES.sv, (p) => p.lang === 'sv' && !SHARED_TYPES.includes(p.type)],
    ['Shared', (p) => SHARED_TYPES.includes(p.type)],
  ];
  for (const [name, test] of sections) {
    const items = ordered.filter(test);
    if (!items.length) continue;
    out.push(`## ${name}`, ...items.map((p) => `- [${p.title}](${pageUrl(p.path)}): ${p.description}`), '');
  }
  out.push('## Contact', m.contact, '');
  return out.join('\n');
}

function main() {
  const m = loadManifest();
  const errors = validateManifest(m);
  if (errors.length) {
    console.error('pages.json is not valid:\n- ' + errors.join('\n- '));
    process.exit(1);
  }
  writeFileSync(join(SITE_DIR, 'sitemap.xml'), buildSitemap(m));
  writeFileSync(join(SITE_DIR, 'llms.txt'), buildLlms(m));
  const pages = [...generatedFiles(m), ...homeFiles(m)];
  for (const f of pages) {
    mkdirSync(dirname(join(SITE_DIR, f.file)), { recursive: true });
    writeFileSync(join(SITE_DIR, f.file), f.html);
  }
  console.log(`wrote site/sitemap.xml, site/llms.txt and ${pages.length} generated page(s)`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
