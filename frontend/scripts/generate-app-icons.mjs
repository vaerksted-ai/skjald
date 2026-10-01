#!/usr/bin/env node
/**
 * Draws the Skjald app icon (design_handoff_skjald_v5, "Skjald Brand" > App icon) and writes
 * it as OPAQUE PNGs (colour type 2, no alpha: App Store Connect rejects icons with an alpha
 * channel, and `tauri icon` writes colour type 6).
 *
 * No dependencies: the icon is a handful of circles, rounded bars and gradients, so it is
 * rasterised here with 4x4 supersampling and encoded with node's zlib. Run:
 *
 *   node scripts/generate-app-icons.mjs
 *
 * Outputs
 *   src-tauri/icons/appearances/{default,dark,tinted,light}-1024.png   the masters
 *   src-tauri/gen/apple/Assets.xcassets/AppIcon.appiconset/            Contents.json + PNGs
 *       (default = any, dark, tinted at 1024 for iOS 18+, plus every legacy size for pre-18)
 *   src-tauri/icons/appearances/desktop-1024.png                       rounded Default with
 *       transparent corners: the source for `npx tauri icon -o <scratch>` (desktop bundle only)
 *
 * The art is full-bleed: iOS applies its own squircle mask, so the tile has no corner radius
 * and no outer shadow. Geometry is the Brand sheet's 180 px preview scaled to the target.
 * "Light" has no iOS appearance slot, so it is shipped as a master only, not in the catalog.
 */
import { deflateSync } from 'node:zlib'
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

/** Brand sheet geometry in its 180 px preview units. Pinned by tests/config/app-icon.test.ts. */
export const ICON = {
  preview: 180,
  disc: 112,
  bar: 10,
  side: 34.7,
  centre: 58.8,
  gap: 9,
  border: 1.5,
  outlineBorder: 6,
  gradient: { angle: 150, stops: [[0, '#FF9A5B'], [0.52, '#FF4FA3'], [1, '#6C3FFF']] },
  darkTile: { angle: 150, stops: [[0, '#1E1A3A'], [1, '#0E0D1C']] },
  lightTile: '#F7F5FB',
  lightDisc: '#1B1730',
  glyph: '#F3EEF6',
}

const hex = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16))

/** CSS linear-gradient(angle) over a w x h box centred at (cx, cy); returns rgb at (x, y). */
function gradientAt(g, cx, cy, w, h, x, y) {
  const a = (g.angle * Math.PI) / 180
  const dx = Math.sin(a)
  const dy = -Math.cos(a)
  const len = Math.abs(w * dx) + Math.abs(h * dy)
  const t = Math.min(1, Math.max(0, ((x - cx) * dx + (y - cy) * dy) / len + 0.5))
  for (let i = 1; i < g.stops.length; i++) {
    const [t0, c0] = g.stops[i - 1]
    const [t1, c1] = g.stops[i]
    if (t <= t1 || i === g.stops.length - 1) {
      const k = Math.min(1, Math.max(0, (t - t0) / (t1 - t0)))
      const a0 = hex(c0)
      const a1 = hex(c1)
      return [0, 1, 2].map((j) => a0[j] + (a1[j] - a0[j]) * k)
    }
  }
}

const over = (dst, src, a) => [0, 1, 2].map((j) => dst[j] * (1 - a) + src[j] * a)

/** Half-plane approximation of a gaussian-blurred disc edge (CSS blur radius = 2 sigma). */
function erfc(x) {
  const z = Math.abs(x)
  const t = 1 / (1 + 0.3275911 * z)
  const y = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))))
  const r = y * Math.exp(-z * z)
  return x >= 0 ? r : 2 - r
}

/** Colour of the icon at (x, y) in preview units. */
function shade(ap, x, y) {
  const c = ICON.preview / 2
  const R = ICON.disc / 2
  const d = Math.hypot(x - c, y - c)
  const inBar = (px, py, i) => {
    const h = i === 1 ? ICON.centre : ICON.side
    const cxb = c + (i - 1) * (ICON.bar + ICON.gap)
    const hw = ICON.bar / 2
    const dxx = Math.abs(px - cxb) // capsule of radius hw
    const dyy = Math.max(0, Math.abs(py - c) - (h / 2 - hw))
    return Math.hypot(dxx, dyy) <= hw
  }
  const barHit = (px, py) => inBar(px, py, 0) || inBar(px, py, 1) || inBar(px, py, 2)
  const discGrad = () => gradientAt(ICON.gradient, c, c, ICON.disc, ICON.disc, x, y)
  const highlight = (a) => d <= R - ICON.border && Math.hypot(x - c, y - 2 - c) > R - ICON.border ? a : 0

  if (ap === 'default') {
    let col = gradientAt(ICON.gradient, c, c, ICON.preview, ICON.preview, x, y)
    if (d <= R) col = over(col, [255, 255, 255], 0.16)
    if (d <= R && d > R - ICON.border) col = over(col, [255, 255, 255], 0.5)
    const h = highlight(0.45)
    if (h) col = over(col, [255, 255, 255], h)
    if (barHit(x, y)) col = [255, 255, 255]
    return col
  }
  if (ap === 'dark') {
    let col = gradientAt(ICON.darkTile, c, c, ICON.preview, ICON.preview, x, y)
    // box-shadow 0 0 40px rgba(255,79,163,.45): blur radius 40 => sigma 20
    const glow = 0.45 * 0.5 * erfc((d - R) / (20 * Math.SQRT2))
    col = over(col, [255, 79, 163], glow)
    if (d <= R) col = discGrad()
    const h = highlight(0.35)
    if (h) col = over(col, [255, 255, 255], h)
    if (barHit(x, y)) col = [255, 255, 255]
    return col
  }
  if (ap === 'tinted') {
    // iOS supplies the tint from luminance, so this is grey: the translucent tile over black,
    // an outline disc and three bars in the glyph colour.
    const g = (() => {
      const ang = (ICON.gradient.angle * Math.PI) / 180
      const len = Math.abs(ICON.preview * Math.sin(ang)) + Math.abs(ICON.preview * Math.cos(ang))
      const t = Math.min(1, Math.max(0, ((x - c) * Math.sin(ang) + (y - c) * -Math.cos(ang)) / len + 0.5))
      return 0.22 + (0.06 - 0.22) * t
    })()
    let col = over([0, 0, 0], [255, 255, 255], g)
    const glyph = hex(ICON.glyph)
    if ((d <= R && d > R - ICON.outlineBorder) || barHit(x, y)) col = glyph
    const l = 0.2126 * col[0] + 0.7152 * col[1] + 0.0722 * col[2]
    return [l, l, l]
  }
  // light
  let col = hex(ICON.lightTile)
  if (d <= R) col = hex(ICON.lightDisc)
  if (inBar(x, y, 0) || inBar(x, y, 2)) col = [255, 255, 255]
  if (inBar(x, y, 1)) {
    const t = Math.min(1, Math.max(0, (x - (c - ICON.bar / 2)) / ICON.bar))
    col = [0, 1, 2].map((j) => hex('#FF8A5B')[j] + (hex('#FF4FA3')[j] - hex('#FF8A5B')[j]) * t)
  }
  return col
}

/** Renders `px` x `px` RGB with 4x4 supersampling. */
export function render(ap, px) {
  const SS = 4
  const k = ICON.preview / px
  const out = Buffer.alloc(px * px * 3)
  for (let j = 0; j < px; j++) {
    for (let i = 0; i < px; i++) {
      let r = 0
      let g = 0
      let b = 0
      for (let sy = 0; sy < SS; sy++) {
        for (let sx = 0; sx < SS; sx++) {
          const col = shade(ap, (i + (sx + 0.5) / SS) * k, (j + (sy + 0.5) / SS) * k)
          r += col[0]
          g += col[1]
          b += col[2]
        }
      }
      const o = (j * px + i) * 3
      out[o] = Math.round(r / (SS * SS))
      out[o + 1] = Math.round(g / (SS * SS))
      out[o + 2] = Math.round(b / (SS * SS))
    }
  }
  return out
}

/**
 * The desktop icon (macOS/Windows do not mask): the Default tile as a rounded square with
 * the Brand sheet's radius (40 of 180) and macOS's ~10 % margin, on transparent. RGBA.
 */
export function renderDesktop(px) {
  const SS = 4
  const margin = 824 / 1024
  const k = ICON.preview / px
  const c = ICON.preview / 2
  const out = Buffer.alloc(px * px * 4)
  const rad = 40
  for (let j = 0; j < px; j++) {
    for (let i = 0; i < px; i++) {
      let r = 0
      let g = 0
      let b = 0
      let a = 0
      for (let sy = 0; sy < SS; sy++) {
        for (let sx = 0; sx < SS; sx++) {
          const x = c + ((i + (sx + 0.5) / SS) * k - c) / margin
          const y = c + ((j + (sy + 0.5) / SS) * k - c) / margin
          const qx = Math.abs(x - c) - (c - rad)
          const qy = Math.abs(y - c) - (c - rad)
          if (Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) > rad || Math.max(qx, qy) > rad) continue
          const col = shade('default', x, y)
          r += col[0]
          g += col[1]
          b += col[2]
          a++
        }
      }
      const o = (j * px + i) * 4
      if (a) {
        out[o] = Math.round(r / a)
        out[o + 1] = Math.round(g / a)
        out[o + 2] = Math.round(b / a)
      }
      out[o + 3] = Math.round((a / (SS * SS)) * 255)
    }
  }
  return out
}

const CRC = new Int32Array(256).map((_, n) => {
  let c = n
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
  return c
})
const crc32 = (buf) => {
  let c = -1
  for (const b of buf) c = CRC[(c ^ b) & 255] ^ (c >>> 8)
  return (c ^ -1) >>> 0
}
const chunk = (type, data) => {
  const t = Buffer.from(type, 'ascii')
  const len = Buffer.alloc(4)
  len.writeUInt32BE(data.length)
  const crc = Buffer.alloc(4)
  crc.writeUInt32BE(crc32(Buffer.concat([t, data])))
  return Buffer.concat([len, t, data, crc])
}

/** PNG, 8-bit RGB (colour type 2, no alpha) or, with `alpha`, RGBA (colour type 6). */
export function encodePng(rgb, px, alpha = false) {
  const ch = alpha ? 4 : 3
  const ihdr = Buffer.alloc(13)
  ihdr.writeUInt32BE(px, 0)
  ihdr.writeUInt32BE(px, 4)
  ihdr[8] = 8
  ihdr[9] = alpha ? 6 : 2
  const raw = Buffer.alloc(px * (px * ch + 1))
  for (let j = 0; j < px; j++) {
    raw[j * (px * ch + 1)] = 0
    rgb.copy(raw, j * (px * ch + 1) + 1, j * px * ch, (j + 1) * px * ch)
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw, { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ])
}

const png = (ap, px) => encodePng(render(ap, px), px)

/** The pre-iOS-18 size set kept from the tauri template: [size pt, scale, idiom, filename]. */
const LEGACY = [
  ['20x20', 2, 'iphone', 'AppIcon-20x20@2x.png'],
  ['20x20', 3, 'iphone', 'AppIcon-20x20@3x.png'],
  ['29x29', 2, 'iphone', 'AppIcon-29x29@2x-1.png'],
  ['29x29', 3, 'iphone', 'AppIcon-29x29@3x.png'],
  ['40x40', 2, 'iphone', 'AppIcon-40x40@2x.png'],
  ['40x40', 3, 'iphone', 'AppIcon-40x40@3x.png'],
  ['60x60', 2, 'iphone', 'AppIcon-60x60@2x.png'],
  ['60x60', 3, 'iphone', 'AppIcon-60x60@3x.png'],
  ['20x20', 1, 'ipad', 'AppIcon-20x20@1x.png'],
  ['20x20', 2, 'ipad', 'AppIcon-20x20@2x-1.png'],
  ['29x29', 1, 'ipad', 'AppIcon-29x29@1x.png'],
  ['29x29', 2, 'ipad', 'AppIcon-29x29@2x.png'],
  ['40x40', 1, 'ipad', 'AppIcon-40x40@1x.png'],
  ['40x40', 2, 'ipad', 'AppIcon-40x40@2x-1.png'],
  ['76x76', 1, 'ipad', 'AppIcon-76x76@1x.png'],
  ['76x76', 2, 'ipad', 'AppIcon-76x76@2x.png'],
  ['83.5x83.5', 2, 'ipad', 'AppIcon-83.5x83.5@2x.png'],
]

export function catalogContents() {
  const images = LEGACY.map(([size, scale, idiom, filename]) => ({
    size,
    idiom,
    filename,
    scale: `${scale}x`,
  }))
  images.push({ size: '1024x1024', idiom: 'ios-marketing', filename: 'AppIcon-512@2x.png', scale: '1x' })
  // iOS 18+: one 1024 per appearance
  images.push({ idiom: 'universal', platform: 'ios', size: '1024x1024', filename: 'AppIcon-1024.png' })
  images.push({
    idiom: 'universal',
    platform: 'ios',
    size: '1024x1024',
    filename: 'AppIcon-1024-dark.png',
    appearances: [{ appearance: 'luminosity', value: 'dark' }],
  })
  images.push({
    idiom: 'universal',
    platform: 'ios',
    size: '1024x1024',
    filename: 'AppIcon-1024-tinted.png',
    appearances: [{ appearance: 'luminosity', value: 'tinted' }],
  })
  return { images, info: { version: 1, author: 'xcode' } }
}

function main() {
  const root = join(dirname(fileURLToPath(import.meta.url)), '..', 'src-tauri')
  const masters = join(root, 'icons', 'appearances')
  const set = join(root, 'gen', 'apple', 'Assets.xcassets', 'AppIcon.appiconset')
  mkdirSync(masters, { recursive: true })
  mkdirSync(set, { recursive: true })

  const big = {}
  for (const ap of ['default', 'dark', 'tinted', 'light']) {
    big[ap] = png(ap, 1024)
    writeFileSync(join(masters, `${ap}-1024.png`), big[ap])
  }
  writeFileSync(join(set, 'AppIcon-512@2x.png'), big.default)
  writeFileSync(join(set, 'AppIcon-1024.png'), big.default)
  writeFileSync(join(set, 'AppIcon-1024-dark.png'), big.dark)
  writeFileSync(join(set, 'AppIcon-1024-tinted.png'), big.tinted)
  // Source for `npx tauri icon` (desktop bundle): rounded, margined, transparent corners.
  // Not shipped to iOS, so alpha is fine here.
  writeFileSync(join(masters, 'desktop-1024.png'), encodePng(renderDesktop(1024), 1024, true))

  const bySize = new Map()
  for (const [size, scale, , filename] of LEGACY) {
    const px = Math.round(parseFloat(size) * scale)
    if (!bySize.has(px)) bySize.set(px, png('default', px))
    writeFileSync(join(set, filename), bySize.get(px))
  }
  writeFileSync(join(set, 'Contents.json'), JSON.stringify(catalogContents(), null, 2) + '\n')
  console.log('wrote', masters, 'and', set)
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main()
