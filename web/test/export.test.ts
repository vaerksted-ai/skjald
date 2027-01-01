import { describe, expect, it } from "vitest";
import { buildDoc, clock, outcomeText, safeFileName, speakerLabel, stamp } from "../src/export/doc";
import { docx } from "../src/export/docx";
import { pdf, winAnsi } from "../src/export/pdf";
import { crc32, zip } from "../src/export/zip";
import type { SavedSession } from "../src/types";

const session: SavedSession = {
  id: "j1",
  title: "Budgetmøde <økonomi> & Åse",
  createdAt: "2026-12-14T09:30:00.000Z",
  durationSeconds: 125,
  language: "da",
  transcript: [
    { start: 0, end: 4, speaker: "S1", text: "Vi flytter budgettet." },
    { start: 65, end: 70, speaker: null, text: "Æblegade 5 (ø) \\ slut" },
  ],
  outcome: {
    summary: "Budgettet flyttes.",
    sections: [{ heading: "Budget", items: [{ t: 0, text: "Flyttes til næste år." }] }],
    decisions: [{ t: 0, text: "Flyt budgettet.", owner: null }],
    actions: [{ t: 65, text: "Send udkast", owner: "Åse" }],
  },
};
const ALL = { outcome: true, transcript: true };

/** Reads the entries of a stored zip from its central directory, checking each CRC. */
function unzip(bytes: Uint8Array): Record<string, string> {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const eocd = bytes.length - 22;
  expect(v.getUint32(eocd, true)).toBe(0x06054b50);
  const count = v.getUint16(eocd + 10, true);
  let at = v.getUint32(eocd + 16, true);
  const out: Record<string, string> = {};
  for (let i = 0; i < count; i++) {
    expect(v.getUint32(at, true)).toBe(0x02014b50);
    const crc = v.getUint32(at + 16, true);
    const size = v.getUint32(at + 24, true);
    const nameLen = v.getUint16(at + 28, true);
    const local = v.getUint32(at + 42, true);
    const name = new TextDecoder().decode(bytes.subarray(at + 46, at + 46 + nameLen));
    const start = local + 30 + v.getUint16(local + 26, true) + v.getUint16(local + 28, true);
    const data = bytes.subarray(start, start + size);
    expect(crc32(data)).toBe(crc);
    out[name] = new TextDecoder().decode(data);
    at += 46 + nameLen;
  }
  return out;
}

describe("doc helpers", () => {
  it("formats moments", () => {
    expect(clock(75)).toBe("01:15");
    expect(clock(3725)).toBe("1:02:05");
    expect(stamp(null)).toBe("");
    expect(stamp(5)).toBe("[00:05] ");
  });
  it("names speakers for people", () => {
    expect(speakerLabel("S2")).toBe("Speaker 2");
    expect(speakerLabel(null)).toBeNull();
  });
  it("keeps file names safe on Windows", () => {
    expect(safeFileName('a/b:c*d?"e<f>g|h')).toBe("a-b-c-d--e-f-g-h");
    expect(safeFileName("  ..  ")).toBe("Skjald session");
  });
  it("adds the owner to an action and a duration to the meta line", () => {
    const d = buildDoc(session);
    expect(d.actions[0]!.text).toBe("Send udkast (Åse)");
    expect(d.meta).toContain("2 min");
    expect(outcomeText(d)).toContain("Decisions");
  });
});

describe("zip", () => {
  it("round-trips entries with a correct CRC", () => {
    const enc = new TextEncoder();
    const out = unzip(zip([{ name: "a.txt", data: enc.encode("hej æøå") }, { name: "dir/b.xml", data: enc.encode("<x/>") }]));
    expect(out).toEqual({ "a.txt": "hej æøå", "dir/b.xml": "<x/>" });
  });
  it("has the known CRC-32 of 123456789", () => expect(crc32(new TextEncoder().encode("123456789"))).toBe(0xcbf43926));
});

describe("docx", () => {
  const files = unzip(docx(buildDoc(session), ALL));
  it("has the parts Word needs", () => {
    expect(Object.keys(files).sort()).toEqual(["[Content_Types].xml", "_rels/.rels", "word/_rels/document.xml.rels", "word/document.xml", "word/styles.xml"]);
  });
  it("escapes markup in the title and keeps Danish letters", () => {
    const xml = files["word/document.xml"]!;
    expect(xml).toContain("Budgetmøde &lt;økonomi&gt; &amp; Åse");
    expect(xml).toContain("Æblegade");
    expect(xml).toContain("Speaker 1");
  });
  it("leaves out what was not asked for", () => {
    const xml = unzip(docx(buildDoc(session), { outcome: true, transcript: false }))["word/document.xml"]!;
    expect(xml).not.toContain("Transcript");
    expect(xml).toContain("Decisions");
  });
  it("drops characters XML cannot hold", () => {
    const d = buildDoc({ ...session, title: "a\u0000b\u0007c" });
    expect(unzip(docx(d, ALL))["word/document.xml"]).toContain("abc");
  });
});

describe("pdf", () => {
  const text = (b: Uint8Array) => Buffer.from(b).toString("latin1");
  const bytes = pdf(buildDoc(session), ALL);
  const s = text(bytes);
  it("is a well formed file: header, trailer and every xref offset on its object", () => {
    expect(s.startsWith("%PDF-1.4")).toBe(true);
    expect(s.trimEnd().endsWith("%%EOF")).toBe(true);
    const startxref = Number(/startxref\n(\d+)/.exec(s)![1]);
    expect(s.slice(startxref, startxref + 4)).toBe("xref");
    [...s.matchAll(/(\d{10}) 00000 n /g)].forEach((m, i) => expect(s.slice(Number(m[1])).startsWith(`${i + 1} 0 obj`)).toBe(true));
  });
  it("writes Danish letters as WinAnsi octal and escapes brackets and backslashes", () => {
    expect(s).toContain("Budgetm\\370de");
    expect(s).toContain("\\306blegade 5 \\(\\370\\) \\\\ slut");
  });
  it("maps characters to the standard font encoding", () => {
    expect(winAnsi("æ")).toBe(0xe6);
    expect(winAnsi("€")).toBe(0x80);
    expect(winAnsi("日")).toBe(0x3f);
  });
  it("starts a new page when the text is long", () => {
    const long: SavedSession = { ...session, transcript: Array.from({ length: 200 }, (_, i) => ({ start: i, end: i + 1, speaker: null, text: "Ord ".repeat(30) })) };
    expect(Number(/\/Count (\d+)/.exec(text(pdf(buildDoc(long), ALL)))![1])).toBeGreaterThan(2);
  });
});
