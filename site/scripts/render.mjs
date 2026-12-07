// Renders the generated pages (source "generated" in site/pages.json) to HTML.
//   node site/scripts/build.mjs   writes them together with sitemap.xml and llms.txt
// Copy lives in site/scripts/content/<lang>/<slug>.json (guides) and _site.json (shared strings).
// Node 20, no packages. check.mjs compares the committed files with this output.
import { readFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import {
  SITE_DIR, ORIGIN, LANG_NAMES, GUIDES_START, GUIDES_END, pageUrl, pageFile, alternatesFor, isLive, isNoindex, homeOf, liveGuides, langLinks,
} from './build.mjs';

const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
// Turns [label](/path/) into a link to a page on this site, after escaping. Used only where a copy file writes that markup.
const inline = (s) => esc(s).replace(/\[([^\]]+)\]\((\/[^)\s]*)\)/g, '<a href="$2">$1</a>');
const readJson = (rel) => JSON.parse(readFileSync(join(SITE_DIR, 'scripts', 'content', rel), 'utf8'));
const slugOf = (path) => path.split('/').filter(Boolean).pop();
const hubOf = (m, lang) => m.pages.find((q) => q.type === 'hub' && q.lang === lang);

const ICON =
  "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'%3E%3Crect width='100' height='100' rx='50' fill='%23FF4FA3'/%3E%3Crect x='38' y='40' width='6' height='20' rx='3' fill='%23fff'/%3E%3Crect x='47' y='32' width='6' height='36' rx='3' fill='%23fff'/%3E%3Crect x='56' y='40' width='6' height='20' rx='3' fill='%23fff'/%3E%3C/svg%3E";
// Cookieless PostHog (memory persistence; autocapture, heatmaps, dead clicks, exceptions and recording all off in code, because the PostHog project is shared and its remote settings allow them) + cta_click on [data-cta].
export const POSTHOG_SNIPPET = `<script>
!function(t,e){var o,n,p,r;e.__SV||(window.posthog=e,e._i=[],e.init=function(i,s,a){function g(t,e){var o=e.split(".");2==o.length&&(t=t[o[0]],e=o[1]),t[e]=function(){t.push([e].concat(Array.prototype.slice.call(arguments,0)))}}(p=t.createElement("script")).type="text/javascript",p.crossOrigin="anonymous",p.async=!0,p.src=s.api_host.replace(".i.posthog.com","-assets.i.posthog.com")+"/static/array.js",(r=t.getElementsByTagName("script")[0]).parentNode.insertBefore(p,r);var u=e;for(void 0!==a?u=e[a]=[]:a="posthog",u.people=u.people||[],u.toString=function(t){var e="posthog";return"posthog"!==a&&(e+="."+a),t||(e+=" (stub)"),e},u.people.toString=function(){return u.toString(1)+".people (stub)"},o="init capture register register_once register_for_session unregister unregister_for_session identify reset opt_in_capturing opt_out_capturing set_config".split(" "),n=0;n<o.length;n++)g(u,o[n]);e._i.push([i,s,a])},e.__SV=1)}(document,window.posthog||[]);
posthog.init('phc_tfrEvZMAfNvPzmof6dHMndPEDuLe4wNdPDBTUJA66Zww',{api_host:'https://eu.i.posthog.com',persistence:'memory',person_profiles:'identified_only',autocapture:false,capture_heatmaps:false,capture_dead_clicks:false,capture_exceptions:false,disable_session_recording:true,enable_recording_console_log:false,defaults:'2025-05-24',before_send:function(e){if(e&&e.properties){var m=document.querySelector('meta[name="page-type"]');e.properties.page_type=m?m.content:'other';e.properties.language=(document.documentElement.lang||'en').split('-')[0]}return e}});
document.addEventListener('click',function(e){var a=e.target.closest&&e.target.closest('[data-cta]');if(a)posthog.capture('cta_click',{cta:a.getAttribute('data-cta'),cta_text:(a.textContent||'').trim().slice(0,80),cta_href:a.getAttribute('href'),page_path:location.pathname},{send_instantly:true})});
</script>`;
// The page-type meta tag feeds before_send in the snippet above. One fixed list for every Maskin, Værksted and Skjald site.
const PAGE_TYPE = { home: 'home', hub: 'hub', guide: 'guide', compare: 'comparison', privacy: 'legal', support: 'other', changelog: 'changelog', thanks: 'other', error: 'other' };
const FONTS =
  'https://fonts.googleapis.com/css2?family=Schibsted+Grotesk:wght@400;500;600;700&family=Source+Serif+4:ital,opsz,wght@0,8..60,400;1,8..60,400&family=JetBrains+Mono:wght@400;500&display=swap';
const LOCALE = { da: 'da_DK', sv: 'sv_SE', en: 'en_US' };

function head(p, m, { titleTag, description, ogType, jsonld }) {
  const url = pageUrl(p.path);
  const noindex = isNoindex(p, m.pages);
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
    `<meta property="og:image" content="${ORIGIN}/assets/og-image-skjald.png">`,
    '<meta name="twitter:card" content="summary_large_image">',
    '<meta name="theme-color" content="#0E0D1C">',
    `<link rel="icon" href="${ICON}">`,
    '<link rel="preconnect" href="https://fonts.googleapis.com">',
    '<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>',
    `<link href="${FONTS}" rel="stylesheet">`,
    '<link rel="stylesheet" href="/assets/seo.css">',
    jsonld ? `<script type="application/ld+json">${JSON.stringify(jsonld)}</script>` : '',
    `<meta name="page-type" content="${PAGE_TYPE[p.type] || 'other'}">`,
    POSTHOG_SNIPPET,
  ]
    .filter(Boolean)
    .join('\n');
}

function nav(p, m, site) {
  const pills = langLinks(p, m.pages)
    .map((l) => `<a href="${l.href}" hreflang="${l.lang}" lang="${l.lang}"${l.current ? ' aria-current="page"' : ''}>${l.lang.toUpperCase()}</a>`)
    .join('');
  return `<header class="nav">
<a class="brand" href="${homeOf(p.lang)}"><span class="logo" aria-hidden="true"><i style="height:10.5px"></i><i style="height:17.8px"></i><i style="height:10.5px"></i></span><b>Skjald</b></a>
<div class="nav-r"><div class="pills">${pills}</div><a class="pill-btn" href="#access">${esc(site.navCta)}</a></div>
</header>`;
}

function footer(p, m, site) {
  const switcher = langLinks(p, m.pages)
    .map((l) => `<a href="${l.href}" lang="${l.lang}" hreflang="${l.lang}"${l.current ? ' aria-current="page"' : ''}>${l.name}</a>`)
    .join('');
  const links = site.footerLinks
    .map(([label, href, en]) => (en ? `<a href="${href}" lang="en">${esc(label)} <small>(EN)</small></a>` : `<a href="${href}">${esc(label)}</a>`))
    .concat('<a href="https://vaerksted.ai">vaerksted.ai</a>')
    .join('');
  return `<footer>
<span>${esc(site.footerBrand)}</span>
<div class="f-r"><nav aria-label="Footer">${links}</nav><nav aria-label="Language">${switcher}</nav></div>
</footer>`;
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
${nav(p, m, site)}
${body}
${footer(p, m, site)}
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

// The same copy script for the board card: own element ids, same behaviour.
const COPY_SCRIPT_BOARD = COPY_SCRIPT.replace(/copy-btn/g, 'copy-btn-board').replace(/'template'/g, "'template-board'").replace(/copy-status/g, 'copy-status-board');

function renderGuide(p, m) {
  const c = readJson(`${p.lang}/${slugOf(p.path)}.json`);
  const site = readJson(`${p.lang}/_site.json`);
  const url = pageUrl(p.path);
  const hub = hubOf(m, p.lang);
  const mail = `mailto:${m.contact}`;
  const homeDl = `${p.lang === 'en' ? '' : `/${p.lang}`}/#download`;
  const a = c.answer;
  const sibs = liveSiblings(p, m);
  const others = (p.also || []).map((x) => m.pages.find((q) => q.path === x)).filter((q) => q && q.type === 'guide' && isLive(q));

  const rows = (list) => list.map(([k, v]) => `<div class="row"><span class="k">${esc(k)}</span><span class="v">${esc(v)}</span></div>`).join('\n');
  const more = sibs.length || others.length
    ? `<section aria-labelledby="more">
<h2 id="more">${esc(c.more.h2)}</h2>
<ul class="more-list">
<li><a href="${homeOf(p.lang)}"><h3>${esc(site.moreHomeLabel)}</h3></a></li>
<li><a href="${hub.path}"><h3>${esc(site.homeGuidesAll)}</h3></a></li>
${sibs.map((s) => `<li><a href="${s.path}"><h3>${esc(s.title)}</h3><span class="d">${esc(s.description)}</span></a></li>`).concat(others.map((s) => `<li><a href="${s.path}" lang="${s.lang}" hreflang="${s.lang}"><h3>${esc(s.title)}</h3><span class="d">${esc(s.description)}</span></a></li>`)).join('\n')}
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
${c.faq.items.map(([q, t]) => `<div><h3>${esc(q)}</h3><p class="serif">${inline(t)}</p></div>`).join('\n')}
</div>
</section>

`
    : '';
  // Optional blocks, used only by a guide whose copy file has the keys: extra sections, a key takeaways list,
  // a privacy link, a line under the privacy text and under the bullets, FAQPage markup, and the answer before the FAQ.
  const sections = (c.sections || [])
    .map(
      (s) => `<section aria-labelledby="${esc(s.id)}">
<h2 id="${esc(s.id)}">${esc(s.h2)}</h2>
${s.paragraphs.map((t) => `<p class="serif">${inline(t)}</p>`).join('\n')}
</section>

`,
    )
    .join('');
  const takeaways = c.keyTakeaways
    ? `<section aria-labelledby="takeaways">
<h2 id="takeaways">${esc(c.keyTakeaways.h2)}</h2>
<ul class="bullets">
${c.keyTakeaways.items.map((t) => `<li>${esc(t)}</li>`).join('\n')}
</ul>
</section>

`
    : '';
  // Optional second copy-and-fill card with short answer blocks (used by the Danish board-minutes section). Own ids so it has its own copy button.
  const board = c.board
    ? `<section aria-labelledby="${esc(c.board.id)}">
<h2 id="${esc(c.board.id)}">${esc(c.board.h2)}</h2>
<p class="serif">${esc(c.board.intro)}</p>
<div class="card" id="template-board">
<div class="card-head">
<div class="card-title">${esc(c.board.card.title)}</div>
<button type="button" class="copy-btn" id="copy-btn-board" hidden data-idle="${esc(c.card.button)}" data-done="${esc(c.card.buttonDone)}" data-ok="${esc(c.card.statusOk)}" data-err="${esc(c.card.statusError)}">${esc(c.card.button)}</button>
</div>
<div class="rows">
${rows(c.board.card.rows)}
</div>
<p class="copy-status" id="copy-status-board" role="status" aria-live="polite"></p>
</div>
<div class="faq">
${c.board.answers.map(([q, t]) => `<div><h3>${esc(q)}</h3><p class="serif">${esc(t)}</p></div>`).join('\n')}
</div>
</section>

`
    : '';
  const privacyLink = a.privacyLink ? `\n<p class="note"><a href="${esc(a.privacyLink.href)}" lang="en">${esc(a.privacyLink.label)}</a></p>` : '';
  const answerLine = a.line ? `\n<p class="body serif">${esc(a.line)}</p>` : '';
  const bulletsNote = a.bulletsNote ? `\n<p class="note">${esc(a.bulletsNote)}</p>` : '';
  const answer = `<section class="answer" id="access" aria-labelledby="answer">
<div class="mono">${esc(a.eyebrow)}</div>
<h2 id="answer">${esc(a.h2)}</h2>
<p class="body serif">${esc(a.body)}</p>${privacyLink}${answerLine}
<ul class="bullets">
${a.bullets.map((b) => `<li>${esc(b)}</li>`).join('\n')}
</ul>${bulletsNote}
<div class="ctas"><a class="cta" href="${esc(homeDl)}" data-cta="download">${esc(a.macLink)}</a><a href="${esc(mail)}" data-cta="email">${esc(a.cta)}</a></div>
<p class="note">${esc(a.macNote)}</p>
</section>

`;
  const tail = c.answerBeforeFaq ? answer + faq : faq + answer;

  const graph = [
    {
      '@type': 'Article',
      headline: c.h1,
      inLanguage: p.lang,
      dateModified: p.lastmod,
      mainEntityOfPage: url,
      publisher: { '@type': 'Organization', name: 'Værksted', url: 'https://vaerksted.ai' },
    },
  ];
  if (c.faq && c.faqSchema) {
    graph.push({
      '@type': 'FAQPage',
      inLanguage: p.lang,
      mainEntity: [...(c.board ? c.board.answers : []), ...c.faq.items].map(([q, t]) => ({
        '@type': 'Question',
        name: q,
        acceptedAnswer: { '@type': 'Answer', text: t.replace(/\[([^\]]+)\]\((\/[^)\s]*)\)/g, '$1') },
      })),
    });
  }
  const jsonld = { '@context': 'https://schema.org', '@graph': graph };

  const body = `<main class="col">
<div class="hero">
<div class="mono pink">${esc(c.eyebrow)}</div>
<h1>${esc(c.h1)}</h1>
<p class="lede serif">${esc(c.lede)}</p>
</div>

${c.example && c.example.above ? example : ''}<div class="card" id="template">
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

${c.example && c.example.above ? '' : example}${sections}${board}${takeaways}${tail}${more}
</main>
<script>${COPY_SCRIPT}</script>${c.board ? `\n<script>${COPY_SCRIPT_BOARD}</script>` : ''}`;

  return shell(p, m, site, body, { titleTag: c.titleTag, description: c.description, ogType: 'article', jsonld });
}

function renderHub(p, m) {
  const site = readJson(`${p.lang}/_site.json`);
  const guides = liveGuides(m.pages, p.lang);
  const cards = guides.length
    ? `<ul class="more-list">
${guides.map((g) => `<li><a href="${g.path}"><h3>${esc(g.title)}</h3><span class="d">${esc(g.description)}</span></a></li>`).join('\n')}
</ul>`
    : `<p class="lede serif">${esc(site.hub.empty)}</p>`;
  const body = `<main class="col">
<div class="hero">
<div class="mono pink">${esc(site.hub.eyebrow)}</div>
<h1>${esc(p.title)}</h1>
</div>
${cards}
</main>`;
  return shell(p, m, site, body, { titleTag: site.hub.titleTag, description: p.description, ogType: 'website' });
}

// The guides section on a home, between the guides markers. Empty at zero live guides.
function homeGuidesBlock(p, m) {
  const own = liveGuides(m.pages, p.lang);
  // The English home has no English guides yet: it lists the Danish and Swedish ones, each link marked with its language.
  const crossLang = !own.length && p.lang === 'en';
  const guides = crossLang ? ['da', 'sv'].flatMap((l) => liveGuides(m.pages, l)) : own;
  if (!guides.length) return '';
  const site = readJson(`${p.lang}/_site.json`);
  const hub = hubOf(m, p.lang);
  const hubLinks = crossLang
    ? '<div style="display:flex;flex-wrap:wrap;gap:8px 24px">' + ['da', 'sv']
        .filter((l) => liveGuides(m.pages, l).length)
        .map((l) => `<a href="${hubOf(m, l).path}" lang="${l}" hreflang="${l}" style="font-size:15px">${esc(readJson(`${l}/_site.json`).homeGuidesAll)} (${LANG_NAMES[l]})</a>`)
        .join('\n') + '</div>'
    : `<a href="${hub.path}" style="font-size:15px">${esc(site.homeGuidesAll)}</a>`;
  const mono = "font-family:'JetBrains Mono',monospace;font-size:10.5px;letter-spacing:.12em;text-transform:uppercase;color:#5CE6FF";
  const card = 'display:flex;flex-direction:column;gap:6px;height:100%;border-radius:20px;border:0.5px solid rgba(243,238,246,.2);background:rgba(243,238,246,.05);padding:20px;box-sizing:border-box;color:#F3EEF6';
  return `<div style="display:flex;flex-direction:column;gap:28px;padding:72px 0;border-top:1px solid rgba(243,238,246,.1)">
<div style="${mono}">${esc(site.hub.eyebrow)}</div>
<ul style="list-style:none;margin:0;padding:0;display:grid;grid-template-columns:repeat(auto-fit,minmax(280px,1fr));gap:16px">
${guides.map((g) => `<li><a href="${g.path}"${crossLang ? ` lang="${g.lang}" hreflang="${g.lang}"` : ''} style="${card}"><h3 style="margin:0;font-size:18px;font-weight:600;letter-spacing:-0.02em">${esc(g.title)}</h3><span style="font-family:'Source Serif 4',Georgia,serif;font-size:16px;line-height:1.45;color:#A9A3BC">${esc(g.description)}</span></a></li>`).join('\n')}
</ul>
${hubLinks}
</div>
`;
}

// The live homes with the guides block rewritten between the markers: [{ path, file, html }].
export function homeFiles(m) {
  return m.pages
    .filter((p) => p.type === 'home' && p.source === 'static' && isLive(p))
    .map((p) => {
      const file = pageFile(p.path);
      const html = readFileSync(join(SITE_DIR, file), 'utf8');
      const a = html.indexOf(GUIDES_START);
      const z = html.indexOf(GUIDES_END);
      if (a < 0 || z < a) throw new Error(`${file}: guides markers missing or out of order`);
      const block = homeGuidesBlock(p, m);
      return { path: p.path, file, html: html.slice(0, a) + GUIDES_START + '\n' + block + html.slice(z) };
    });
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
