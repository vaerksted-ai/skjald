#!/usr/bin/env node
/**
 * Mac menu bar icon (design v5.1, Skjald Brand sheet 02b): a template image, black on a
 * transparent ground, 22 pt canvas (written at 2x = 44 px), 1.5 pt stroke, a ring plus
 * three bars; while recording the bars become a filled dot. Never coloured: macOS tints a
 * template image to the menu bar.
 *
 * No dependencies. Writes src-tauri/icons/menubar/{idle,recording}.png (@2x), which tray.rs
 * embeds and marks as a template. Run: node scripts/generate-menubar-icons.mjs
 */
import { deflateSync } from 'node:zlib';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const PT = 22; // canvas in points
const SCALE = 2; // @2x
const SIZE = PT * SCALE;
const SS = 8; // supersampling per axis
const STROKE = 1.5;

/** Distance from (x, y) to segment a-b. */
function segDist(x, y, ax, ay, bx, by) {
  const dx = bx - ax;
  const dy = by - ay;
  const t = Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy || 1)));
  return Math.hypot(x - (ax + t * dx), y - (ay + t * dy));
}

/** Coverage test in point space for the brand's SVG: ring r 8.5 and bars at x 8, 11, 14. */
function inside(x, y, recording) {
  const r = Math.hypot(x - 11, y - 11);
  if (Math.abs(r - 8.5) <= STROKE / 2) return true;
  if (recording) return r <= 3.25; // the filled dot
  const bars = [
    [8, 9.5, 12.5],
    [11, 7.5, 14.5],
    [14, 9.5, 12.5],
  ];
  return bars.some(([bx, y1, y2]) => segDist(x, y, bx, y1, bx, y2) <= STROKE / 2);
}

function render(recording) {
  const alpha = new Uint8Array(SIZE * SIZE);
  for (let py = 0; py < SIZE; py++) {
    for (let px = 0; px < SIZE; px++) {
      let hits = 0;
      for (let sy = 0; sy < SS; sy++) {
        for (let sx = 0; sx < SS; sx++) {
          const x = (px + (sx + 0.5) / SS) / SCALE;
          const y = (py + (sy + 0.5) / SS) / SCALE;
          if (inside(x, y, recording)) hits++;
        }
      }
      alpha[py * SIZE + px] = Math.round((hits / (SS * SS)) * 255);
    }
  }
  return alpha;
}

const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, 'ascii'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
}

/** Grey + alpha PNG (colour type 4): black ink, the coverage as alpha. */
function encodePng(alpha) {
  const raw = Buffer.alloc(SIZE * (1 + SIZE * 2));
  for (let y = 0; y < SIZE; y++) {
    const row = y * (1 + SIZE * 2);
    raw[row] = 0;
    for (let x = 0; x < SIZE; x++) {
      raw[row + 1 + x * 2] = 0;
      raw[row + 2 + x * 2] = alpha[y * SIZE + x];
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(SIZE, 0);
  ihdr.writeUInt32BE(SIZE, 4);
  ihdr[8] = 8;
  ihdr[9] = 4;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw, { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

const out = join(dirname(fileURLToPath(import.meta.url)), '..', 'src-tauri', 'icons', 'menubar');
mkdirSync(out, { recursive: true });
for (const [name, recording] of [['idle', false], ['recording', true]]) {
  writeFileSync(join(out, `${name}.png`), encodePng(render(recording)));
  console.log(`wrote ${join(out, `${name}.png`)}`);
}
