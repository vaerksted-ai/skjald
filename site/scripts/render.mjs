// Renders the generated pages (source "generated" in site/pages.json) to HTML.
//   node site/scripts/build.mjs   writes them together with sitemap.xml and llms.txt
// Copy lives in site/scripts/content/<lang>/<slug>.json (guides) and _site.json (shared strings).
// Node 20, no packages. check.mjs compares the committed files with this output.
import { readFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { SITE_DIR, ORIGIN, pageUrl, pageFile, alternatesFor, isLive } from './build.mjs';

const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const readJson = (rel) => JSON.parse(readFileSync(join(SITE_DIR, 'scripts', 'content', rel), 'utf8'));
const slugOf = (path) => path.split('/').filter(Boolean).pop();
const homeOf = (lang) => (lang === 'en' ? '/' : `/${lang}/`);
const hubOf = (m, lang) => m.pages.find((q) => q.type === 'hub' && q.lang === lang);

const ICON =
  "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'%3E%3Crect width='100' height='100' rx='50' fill='%23FF4FA3'/%3E%3Crect x='38' y='40' width='6' height='20' rx='3' fill='%23fff'/%3E%3Crect x='47' y='32' width='6' height='36' rx='3' fill='%23fff'/%3E%3Crect x='56' y='40' width='6' height='20' rx='3' fill='%23fff'/%3E%3C/svg%3E";
const FONTS =
  'https://fonts.googleapis.com/css2?family=Schibsted+Grotesk:wght@400;500;600;700&family=Source+Serif+4:ital,opsz,wght@0,8..60,400;1,8..60,400&family=JetBrains+Mono:wght@400;500&display=swap';
const LOCALE = { da: 'da_DK', sv: 'sv_SE', en: 'en_US' };
const LANG_NAME = { da: 'Dansk', sv: 'Svenska', en: 'English' };

function head(p, m, { titleTag, description, ogType, jsonld }) {
  const url = pageUrl(p.path);
  const noindex = !isLive(p) || p.noindex === true;
  const alts = alternatesFor(p, m.pages)
    .map((a) => `<link rel="alternate" hreflang="${a.hreflang}" href="${esc(a.href)}">`)
    .join('\n');
  return [
    '<meta charset="utf-8">',
    '<meta name="viewport" content="width=device-width, initial-scale=1">',
    `<title>${esc(titleTag)}</title>`,
    description ? `<meta name="description" content="${esc(description)}">` : '',
    noindex ? '<meta name="robots" content="noindex, follow">' : '',
    `<link rel="canonical" href="${esc(url)}">`,
    alts,
    `<meta property="og:type" content="${ogType}">`,
    '<meta property="og:site_name" content="Skjald">',
    `<meta property="og:locale" content="${LOCALE[p.lang]}">`,
    `<meta property="og:title" content="${esc(titleTag)}">`,
    description ? `<meta property="og:description" content="${esc(description)}">` : '',
    `<meta property="og:url" content="${esc(url)}">`,
    `<meta property="og:image" content="${ORIGIN}/assets/shot-outcome.png">`,
    '<meta name="twitter:card" content="summary_large_image">',
    '<meta name="theme-color" content="#0E0D1C">',
    `<link rel="icon" href="${ICON}">`,
    '<link rel="preconnect" href="https://fonts.googleapis.com">',
    '<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>',
    `<link href="${FONTS}" rel="stylesheet">`,
    '<link rel="stylesheet" href="/assets/seo.css">',
    jsonld ? `<script type="application/ld+json">${JSON.stringify(jsonld)}</script>` : '',
  ]
    .filter(Boolean)
    .join('\n');
}

function nav(p, site) {
  return `<header class="nav">
<a class="brand" href="${homeOf(p.lang)}"><span class="logo" aria-hidden="true"><i style="height:10.5px"></i><i style="height:17.8px"></i><i style="height:10.5px"></i></span><b>Skjald</b></a>
<div class="nav-r"><div class="pills"><a href="/" hreflang="en" lang="en">EN</a><a href="${homeOf(p.lang)}" hreflang="${p.lang}" lang="${p.lang}" aria-current="page">${p.lang.toUpperCase()}</a></div><a class="pill-btn" href="#access">${esc(site.navCta)}</a></div>
</header>`;
}

function footer(p, site) {
  const links = site.footerLinks
    .map(([label, href, en]) => (en ? `<a href="${href}" lang="en">${esc(label)} <small>(EN)</small></a>` : `<a href="${href}">${esc(label)}</a>`))
    .concat('<a href="https://vaerksted.ai">vaerksted.ai</a>')
    .join('');
  return `<footer>
<span>${esc(site.footerBrand)}</span>
<div class="f-r"><nav aria-label="Footer">${links}</nav><nav aria-label="Language"><a href="/" lang="en" hreflang="en">English</a><a href="${homeOf(p.lang)}" lang="${p.lang}" hreflang="${p.lang}" aria-current="page">${LANG_NAME[p.lang]}</a></nav></div>
</footer>`;
}

function crumbs(p, m, c, site) {
  const hub = hubOf(m, p.lang);
  const [a, b, last] = c.breadcrumb;
  return `<nav class="crumbs" aria-label="${esc(site.breadcrumbLabel)}"><ol>
<li><a href="${homeOf(p.lang)}">${esc(a)}</a></li>
<li><a href="${hub.path}">${esc(b)}</a></li>
<li aria-current="page">${esc(last)}</li>
</ol></nav>`;
}

function shell(p, m, site, body, headOpts) {
  return `<!DOCTYPE html>
<html lang="${p.lang}">
<head>
${head(p, m, headOpts)}
</head>
<body>
<div class="page">
<div class="glow"></div>
<div class="wrap">
${nav(p, site)}
${body}
${footer(p, site)}
</div>
</div>
</body>
</html>
`;
}

// Live guides in the same language that this page lists as related (1 or 2 paths).
const liveSiblings = (p, m) =>
  p.related.map((r) => m.pages.find((q) => q.path === r)).filter((q) => q && q.type === 'guide' && q.lang === p.lang && isLive(q));

const COPY_SCRIPT = `(function(){var b=document.getElementById('copy-btn');if(!b)return;
var card=document.getElementById('template'),st=document.getElementById('copy-status'),rows=card.querySelectorAll('.row'),t;
function text(){return Array.prototype.map.call(rows,function(r){return r.children[0].textContent+': '+r.children[1].textContent}).join('\\n')}
function fail(){card.classList.add('copy-failed');st.textContent=b.getAttribute('data-err')}
b.hidden=false;
b.addEventListener('click',function(){
var w=navigator.clipboard&&navigator.clipboard.writeText?navigator.clipboard.writeText(text()):Promise.reject();
w.then(function(){card.classList.remove('copy-failed');st.textContent=b.getAttribute('data-ok');b.textContent=b.getAttribute('data-done');b.classList.add('done');
clearTimeout(t);t=setTimeout(function(){b.textContent=b.getAttribute('data-idle');b.classList.remove('done');st.textContent=''},2000)},fail)})})();`;

function renderGuide(p, m) {
  const c = readJson(`${p.lang}/${slugOf(p.path)}.json`);
  const site = readJson(`${p.lang}/_site.json`);
  const url = pageUrl(p.path);
  const hub = hubOf(m, p.lang);
  const mail = `mailto:${m.contact}`;
  const a = c.answer;
  const sibs = liveSiblings(p, m);

  const rows = (list) => list.map(([k, v]) => `<div class="row"><span class="k">${esc(k)}</span><span class="v">${esc(v)}</span></div>`).join('\n');
  const more = sibs.length
    ? `<section aria-labelledby="more">
<h2 id="more">${esc(c.more.h2)}</h2>
<ul class="more-list">
<li><a href="${homeOf(p.lang)}"><h3>${esc(site.moreHomeLabel)}</h3></a></li>
${sibs.map((s) => `<li><a href="${s.path}"><h3>${esc(s.title)}</h3><span class="d">${esc(s.description)}</span></a></li>`).join('\n')}
</ul>
</section>`
    : '';
  // The worked example and the FAQ are optional: a page without approved copy for them leaves the keys out.
  const example = c.example
    ? `<section aria-labelledby="example">
<h2 id="example">${esc(c.example.h2)}</h2>
<p class="example-intro serif">${esc(c.example.intro)}</p>
<div class="card"><div class="rows">
${rows(c.example.rows)}
</div></div>
</section>

`
    : '';
  const faq = c.faq
    ? `<section aria-labelledby="faq">
<h2 id="faq">${esc(c.faq.h2)}</h2>
<div class="faq">
${c.faq.items.map(([q, t]) => `<div><h3>${esc(q)}</h3><p class="serif">${esc(t)}</p></div>`).join('\n')}
</div>
</section>

`
    : '';

  const jsonld = {
    '@context': 'https://schema.org',
    '@graph': [
      {
        '@type': 'Article',
        headline: c.h1,
        inLanguage: p.lang,
        dateModified: p.lastmod,
        mainEntityOfPage: url,
        publisher: { '@type': 'Organization', name: 'Værksted', url: 'https://vaerksted.ai' },
      },
      {
        '@type': 'BreadcrumbList',
        itemListElement: [
          { '@type': 'ListItem', position: 1, name: c.breadcrumb[0], item: pageUrl(homeOf(p.lang)) },
          { '@type': 'ListItem', position: 2, name: c.breadcrumb[1], item: pageUrl(hub.path) },
          { '@type': 'ListItem', position: 3, name: c.breadcrumb[2], item: url },
        ],
      },
    ],
  };

  const body = `${crumbs(p, m, c, site)}
<main class="col">
<div class="hero">
<div class="mono pink">${esc(c.eyebrow)}</div>
<h1>${esc(c.h1)}</h1>
<p class="lede serif">${esc(c.lede)}</p>
</div>

<div class="card" id="template">
<div class="card-head">
<div class="card-title">${esc(c.card.title)}</div>
<button type="button" class="copy-btn" id="copy-btn" hidden data-idle="${esc(c.card.button)}" data-done="${esc(c.card.buttonDone)}" data-ok="${esc(c.card.statusOk)}" data-err="${esc(c.card.statusError)}">${esc(c.card.button)}</button>
</div>
<div class="rows">
${rows(c.card.rows)}
</div>
<p class="copy-status" id="copy-status" role="status" aria-live="polite"></p>
</div>

<section aria-labelledby="howto">
<h2 id="howto">${esc(c.howto.h2)}</h2>
<ol class="steps">
${c.howto.steps.map(([s, t]) => `<li><span><strong>${esc(s)}</strong>${esc(t)}</span></li>`).join('\n')}
</ol>
</section>

${example}${faq}<section class="answer" id="access" aria-labelledby="answer">
<div class="mono">${esc(a.eyebrow)}</div>
<h2 id="answer">${esc(a.h2)}</h2>
<p class="body serif">${esc(a.body)}</p>
<ul class="bullets">
${a.bullets.map((b) => `<li>${esc(b)}</li>`).join('\n')}
</ul>
<div class="ctas"><a class="cta" href="${esc(mail)}" data-cta="email">${esc(a.cta)}</a><a href="https://downloads.vaerksted.ai/Skjald-latest.dmg" data-cta="download">${esc(a.macLink)}</a></div>
<p class="note">${esc(a.macNote)}</p>
<p class="note">${esc(a.planned[0])}<a href="${esc(mail)}?subject=${encodeURIComponent(a.plannedSubject)}" data-cta="email">${esc(a.planned[1])}</a>${esc(a.planned[2])}</p>
</section>

${more}
</main>
<script>${COPY_SCRIPT}</script>`;

  return shell(p, m, site, body, { titleTag: c.titleTag, description: c.description, ogType: 'article', jsonld });
}

function renderHub(p, m) {
  const site = readJson(`${p.lang}/_site.json`);
  const guides = m.pages.filter((q) => q.type === 'guide' && q.lang === p.lang && isLive(q));
  const ordered = [...guides.filter((g) => g.featured), ...guides.filter((g) => !g.featured)];
  const cards = ordered.length
    ? `<ul class="more-list">
${ordered.map((g) => `<li><a href="${g.path}"><h3>${esc(g.title)}</h3><span class="d">${esc(g.description)}</span></a></li>`).join('\n')}
</ul>`
    : '';
  const body = `<main class="col">
<div class="hero">
<div class="mono pink">${esc(site.hub.eyebrow)}</div>
<h1>${esc(p.title)}</h1>
</div>
${cards}
</main>`;
  return shell(p, m, site, body, { titleTag: site.hub.titleTag, description: p.description, ogType: 'website' });
}

// Every generated page that is past draft and has copy: [{ path, file, html }].
export function generatedFiles(m) {
  const out = [];
  for (const p of m.pages) {
    if (p.source !== 'generated' || p.status === 'draft') continue;
    if (p.type === 'hub') out.push({ path: p.path, file: pageFile(p.path), html: renderHub(p, m) });
    else if (p.type === 'guide' && existsSync(join(SITE_DIR, 'scripts', 'content', p.lang, `${slugOf(p.path)}.json`))) {
      out.push({ path: p.path, file: pageFile(p.path), html: renderGuide(p, m) });
    }
  }
  return out;
}
