#!/usr/bin/env node
/**
 * Apple Watch assets (design_handoff_skjald_v5, "Skjald Brand" 02c):
 *
 *  - The watch app icon. watchOS masks it to a circle, so the art runs to the edge and the glyph
 *    stays inside the inner 62 % (the 112 / 180 disc of the iOS Default icon), which is exactly
 *    the iOS Default master. The 1024 px opaque PNG is copied into the watch's asset catalog.
 *  - Complication glyphs as vector PDFs, one colour (the system tints them): the circular
 *    ring plus three bars, and the three bars alone (rectangular and inline).
 *
 * No dependencies; the PDFs are written by hand. Run `node scripts/generate-app-icons.mjs` first
 * so the 1024 master exists, then:
 *
 *   node scripts/generate-watch-assets.mjs
 */
import { copyFileSync, mkdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

/** Brand sheet geometry, in points on the sheet's circular complication (92 pt ring) and the inline mark. */
export const GLYPH = {
  circular: { size: 92, ring: 5.98, bar: 4.14, side: 14.72, centre: 27.6, gap: 3.68 },
  bars: { bar: 3, side: 9, centre: 16, gap: 2.5 },
}

const K = 0.5522847498 // cubic Bezier circle constant

/** Path of a capsule (pill) centred at (cx, cy), `w` wide and `h` tall, y up. */
function capsule(cx, cy, w, h) {
  const r = w / 2
  const x0 = cx - r
  const x1 = cx + r
  const top = cy + h / 2
  const bottom = cy - h / 2
  const k = r * K
  return [
    `${x0} ${bottom + r} m`,
    `${x0} ${top - r} l`,
    `${x0} ${top - r + k} ${cx - k} ${top} ${cx} ${top} c`,
    `${cx + k} ${top} ${x1} ${top - r + k} ${x1} ${top - r} c`,
    `${x1} ${bottom + r} l`,
    `${x1} ${bottom + r - k} ${cx + k} ${bottom} ${cx} ${bottom} c`,
    `${cx - k} ${bottom} ${x0} ${bottom + r - k} ${x0} ${bottom + r} c`,
    'h',
  ].join('\n')
}

function circle(cx, cy, r) {
  const k = r * K
  return [
    `${cx + r} ${cy} m`,
    `${cx + r} ${cy + k} ${cx + k} ${cy + r} ${cx} ${cy + r} c`,
    `${cx - k} ${cy + r} ${cx - r} ${cy + k} ${cx - r} ${cy} c`,
    `${cx - r} ${cy - k} ${cx - k} ${cy - r} ${cx} ${cy - r} c`,
    `${cx + k} ${cy - r} ${cx + r} ${cy - k} ${cx + r} ${cy} c`,
    'h',
  ].join('\n')
}

function barsPath(cx, cy, g) {
  return [-1, 0, 1]
    .map((i) => capsule(cx + i * (g.bar + g.gap), cy, g.bar, i === 0 ? g.centre : g.side))
    .join('\n')
}

/** A one-page PDF `w` x `h` pt whose content stream is `content` (black, template-rendered by the system). */
export function pdf(w, h, content) {
  const stream = `0 0 0 rg 0 0 0 RG\n${content}\n`
  const objs = [
    '<< /Type /Catalog /Pages 2 0 R >>',
    '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
    `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${w} ${h}] /Contents 4 0 R /Resources << >> >>`,
    `<< /Length ${Buffer.byteLength(stream)} >>\nstream\n${stream}endstream`,
  ]
  let out = '%PDF-1.4\n'
  const offsets = []
  objs.forEach((o, i) => {
    offsets.push(Buffer.byteLength(out))
    out += `${i + 1} 0 obj\n${o}\nendobj\n`
  })
  const xref = Buffer.byteLength(out)
  out += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n`
  for (const off of offsets) out += `${String(off).padStart(10, '0')} 00000 n \n`
  out += `trailer\n<< /Size ${objs.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`
  return out
}

/** Circular complication: a ring with three bars inside (the ring is a stroked circle). */
export function circularPdf() {
  const g = GLYPH.circular
  const c = g.size / 2
  const content = [
    `${g.ring} w`,
    circle(c, c, c - g.ring / 2),
    'S',
    barsPath(c, c, g),
    'f',
  ].join('\n')
  return pdf(g.size, g.size, content)
}

/** Three bars alone, for the rectangular and inline complications. */
export function barsPdf() {
  const g = GLYPH.bars
  const w = g.bar * 3 + g.gap * 2
  return pdf(w, g.centre, [barsPath(w / 2, g.centre / 2, g), 'f'].join('\n'))
}

const contents = (filename) =>
  JSON.stringify(
    {
      images: [{ idiom: 'universal', filename }],
      info: { version: 1, author: 'xcode' },
      properties: { 'preserves-vector-representation': true, 'template-rendering-intent': 'template' },
    },
    null,
    2,
  ) + '\n'

function main() {
  const root = join(dirname(fileURLToPath(import.meta.url)), '..', 'src-tauri')
  const apple = join(root, 'gen', 'apple')

  // App icon (single 1024 for watchOS 10+).
  const icon = join(apple, 'SkjaldWatch', 'Assets.xcassets', 'AppIcon.appiconset')
  mkdirSync(icon, { recursive: true })
  copyFileSync(join(root, 'icons', 'appearances', 'default-1024.png'), join(icon, 'AppIcon-1024.png'))
  writeFileSync(
    join(icon, 'Contents.json'),
    JSON.stringify(
      { images: [{ filename: 'AppIcon-1024.png', idiom: 'universal', platform: 'watchos', size: '1024x1024' }], info: { version: 1, author: 'xcode' } },
      null,
      2,
    ) + '\n',
  )
  writeFileSync(join(apple, 'SkjaldWatch', 'Assets.xcassets', 'Contents.json'), JSON.stringify({ info: { version: 1, author: 'xcode' } }, null, 2) + '\n')

  // Complication glyphs.
  const comp = join(apple, 'SkjaldWatchComplication', 'Assets.xcassets')
  for (const [name, doc] of [['ComplicationCircular', circularPdf()], ['ComplicationBars', barsPdf()]]) {
    const dir = join(comp, `${name}.imageset`)
    mkdirSync(dir, { recursive: true })
    writeFileSync(join(dir, `${name}.pdf`), doc)
    writeFileSync(join(dir, 'Contents.json'), contents(`${name}.pdf`))
  }
  writeFileSync(join(comp, 'Contents.json'), JSON.stringify({ info: { version: 1, author: 'xcode' } }, null, 2) + '\n')
  console.log('wrote the watch icon and complication glyphs under', apple)
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main()
