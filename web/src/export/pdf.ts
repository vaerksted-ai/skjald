import type { Doc, Include } from "./doc";
import { stamp } from "./doc";

/**
 * Port of `pdf` in skjald-core/src/sharing/export.rs. The PDF is written directly with the standard
 * Helvetica and Courier fonts every reader has, so no library is needed.
 */

/** Standard Helvetica widths (1/1000 em) for ASCII 32..=126, from the Adobe AFM. */
const HELVETICA = [
  278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556,
  556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833,
  722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556,
  556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334,
  260, 334, 584,
];
const HELVETICA_BOLD = [
  278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556,
  556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833,
  722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611,
  556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389,
  280, 389, 584,
];

const WIN_ANSI: Record<string, number> = {
  "€": 0x80, "‚": 0x82, "„": 0x84, "…": 0x85, "‘": 0x91, "’": 0x92, "“": 0x93, "”": 0x94, "•": 0x95,
  "–": 0x96, "—": 0x97, "™": 0x99, "Œ": 0x8c, "œ": 0x9c, "Š": 0x8a, "š": 0x9a, "Ž": 0x8e, "ž": 0x9e,
};

/** A char as a WinAnsi byte (the standard fonts' encoding). Covers Danish, German, Swedish, French; anything else is "?". */
export function winAnsi(c: string): number {
  const code = c.codePointAt(0)!;
  if (code >= 0x20 && code <= 0x7e) return code;
  if (code >= 0xa0 && code <= 0xff) return code;
  return WIN_ANSI[c] ?? 0x3f;
}
const bytesOf = (s: string) => [...s].map(winAnsi);

type Font = "regular" | "bold" | "mono";
const FONT_NAME: Record<Font, string> = { regular: "F1", bold: "F2", mono: "F3" };

function width(font: Font, byte: number, size: number): number {
  let units: number;
  if (font === "mono") units = 600;
  else {
    const table = font === "bold" ? HELVETICA_BOLD : HELVETICA;
    if (byte >= 32 && byte <= 126) units = table[byte - 32]!;
    else if (byte === 0xc6) units = 1000;
    else if (byte === 0xe6) units = 889;
    else if (byte >= 0xc0 && byte <= 0xde) units = 722;
    else units = font === "bold" ? 611 : 556;
  }
  return (units * size) / 1000;
}

const PAGE_W = 595;
const PAGE_H = 842;
const MARGIN = 56;

type Prefix = [font: Font, size: number, gray: number, text: string];

class Pdf {
  pages: string[] = [];
  current = "";
  y = PAGE_H - MARGIN;

  ensure(height: number) {
    if (this.y - height < MARGIN) {
      this.pages.push(this.current);
      this.current = "";
      this.y = PAGE_H - MARGIN;
    }
  }
  gap(h: number) {
    this.y -= h;
  }

  /** Wrapped text: `prefix` runs first, then `text` indented under them. */
  text(prefix: Prefix[], font: Font, size: number, gray: number, text: string) {
    const leading = size * 1.4;
    const max = PAGE_W - 2 * MARGIN;
    let x0 = MARGIN;
    this.ensure(leading);
    for (const [pf, ps, pg, pt] of prefix) {
      const bytes = bytesOf(pt);
      this.run(pf, ps, pg, x0, bytes);
      x0 += bytes.reduce((n, b) => n + width(pf, b, ps), 0);
    }
    const indent = x0;
    let line: number[] = [];
    let w = 0;
    for (const word of text.split(" ")) {
      const bytes = bytesOf(word);
      const ww = bytes.reduce((n, b) => n + width(font, b, size), 0);
      const space = line.length === 0 ? 0 : width(font, 32, size);
      if (line.length > 0 && indent + w + space + ww > MARGIN + max) {
        this.run(font, size, gray, indent, line);
        this.y -= leading;
        this.ensure(leading);
        line = [];
        w = 0;
      }
      if (line.length > 0) {
        line.push(32);
        w += space;
      }
      line.push(...bytes);
      w += ww;
    }
    this.run(font, size, gray, indent, line);
    this.y -= leading;
  }

  run(font: Font, size: number, gray: number, x: number, bytes: number[]) {
    let s = "";
    for (const b of bytes) {
      if (b === 0x28 || b === 0x29 || b === 0x5c) s += "\\" + String.fromCharCode(b);
      else if (b >= 32 && b <= 126) s += String.fromCharCode(b);
      else s += "\\" + b.toString(8).padStart(3, "0");
    }
    this.current += `BT ${gray} g /${FONT_NAME[font]} ${size.toFixed(1)} Tf ${x.toFixed(2)} ${(this.y - size).toFixed(2)} Td (${s}) Tj ET\n`;
  }

  finish(): Uint8Array {
    if (this.current !== "" || this.pages.length === 0) {
      this.pages.push(this.current);
      this.current = "";
    }
    const n = this.pages.length;
    // Objects: 1 catalog, 2 pages, 3-5 fonts, then a page and its content for each page.
    const objects: string[] = new Array(5 + 2 * n).fill("");
    objects[0] = "<< /Type /Catalog /Pages 2 0 R >>";
    objects[1] = `<< /Type /Pages /Kids [${Array.from({ length: n }, (_, i) => `${6 + 2 * i} 0 R`).join(" ")}] /Count ${n} >>`;
    ["Helvetica", "Helvetica-Bold", "Courier"].forEach((base, i) => {
      objects[2 + i] = `<< /Type /Font /Subtype /Type1 /BaseFont /${base} /Encoding /WinAnsiEncoding >>`;
    });
    this.pages.forEach((content, i) => {
      const page = 6 + 2 * i;
      objects[page - 1] = `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${PAGE_W} ${PAGE_H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> /Contents ${page + 1} 0 R >>`;
      objects[page] = `<< /Length ${content.length} >>\nstream\n${content}endstream`;
    });
    // Every byte of the file is one char (latin1), so offsets and /Length count bytes.
    let out = "%PDF-1.4\n%âãÏÓ\n";
    const offsets: number[] = [];
    objects.forEach((obj, i) => {
      offsets.push(out.length);
      out += `${i + 1} 0 obj\n${obj}\nendobj\n`;
    });
    const xref = out.length;
    out += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
    for (const off of offsets) out += `${String(off).padStart(10, "0")} 00000 n \n`;
    out += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
    const bytes = new Uint8Array(out.length);
    for (let i = 0; i < out.length; i++) bytes[i] = out.charCodeAt(i) & 0xff;
    return bytes;
  }
}

export function pdf(doc: Doc, include: Include): Uint8Array {
  const p = new Pdf();
  const muted = 0.4;
  p.text([], "bold", 20, 0, doc.title);
  p.gap(2);
  p.text([], "mono", 8.5, muted, doc.meta.toUpperCase());
  const heading = (h: string) => {
    p.gap(14);
    p.ensure(40);
    p.text([], "mono", 8.5, muted, h.toUpperCase());
    p.gap(2);
  };
  if (include.outcome) {
    if (doc.sections.length) {
      heading("Summary");
      for (const g of doc.sections) {
        p.ensure(40);
        p.text([], "bold", 11.5, 0, g.heading);
        for (const i of g.items) {
          const prefix: Prefix[] = [["regular", 11, 0, "• "]];
          if (i.t !== null && i.t >= 0) prefix.push(["mono", 9, muted, stamp(i.t)]);
          p.text(prefix, "regular", 11, 0, i.text);
          p.gap(2);
        }
        p.gap(4);
      }
    } else if (doc.summary) {
      heading("Summary");
      for (const para of doc.summary.split("\n\n")) {
        p.text([], "regular", 11.5, 0, para.replace(/\n/g, " "));
        p.gap(4);
      }
    }
    const lists: Array<[string, Doc["decisions"], boolean]> = [["Decisions", doc.decisions, true], ["Actions", doc.actions, false]];
    for (const [h, list, numbered] of lists) {
      if (!list.length) continue;
      heading(h);
      list.forEach((item, i) => {
        const prefix: Prefix[] = [["regular", 11, 0, numbered ? `${i + 1}. ` : "• "]];
        if (item.t !== null && item.t >= 0) prefix.push(["mono", 9, muted, stamp(item.t)]);
        p.text(prefix, "regular", 11, 0, item.text);
        p.gap(2);
      });
    }
  }
  if (include.transcript && doc.lines.length) {
    heading("Transcript");
    for (const l of doc.lines) {
      const prefix: Prefix[] = [["mono", 8.5, muted, stamp(l.t)]];
      if (l.speaker) prefix.push(["bold", 10.5, 0, `${l.speaker}  `]);
      p.text(prefix, "regular", 10.5, 0, l.text);
      p.gap(2);
    }
  }
  p.gap(16);
  p.text([], "mono", 8, muted, "WRITTEN BY SKJALD");
  return p.finish();
}
