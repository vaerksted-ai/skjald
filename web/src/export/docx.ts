import type { Doc, Include } from "./doc";
import { stamp } from "./doc";
import { zip } from "./zip";

/** Port of `docx` in skjald-core/src/sharing/export.rs: a .docx is a zip of XML parts. */

// eslint-disable-next-line no-control-regex
const xmlEscape = (s: string) => s.replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/g, "").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

type Run = [text: string, bold: boolean, muted: boolean];

function para(style: string | null, runs: Run[]): string {
  const pPr = style ? `<w:pPr><w:pStyle w:val="${style}"/></w:pPr>` : "";
  const body = runs
    .filter(([t]) => t !== "")
    .map(([text, bold, muted]) => {
      const rPr = (bold ? "<w:b/>" : "") + (muted ? '<w:color w:val="6B655F"/>' : "");
      return `<w:r>${rPr ? `<w:rPr>${rPr}</w:rPr>` : ""}<w:t xml:space="preserve">${xmlEscape(text)}</w:t></w:r>`;
    })
    .join("");
  return `<w:p>${pPr}${body}</w:p>`;
}

const XML = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';

export function docx(doc: Doc, include: Include): Uint8Array {
  let body = para("Title", [[doc.title, false, false]]) + para(null, [[doc.meta, false, true]]);
  if (include.outcome) {
    if (doc.sections.length) {
      body += para("Heading1", [["Summary", false, false]]);
      for (const g of doc.sections) {
        body += para(null, [[g.heading, true, false]]);
        for (const i of g.items) body += para(null, [["• ", false, false], [stamp(i.t), false, true], [i.text, false, false]]);
      }
    } else if (doc.summary) {
      body += para("Heading1", [["Summary", false, false]]);
      for (const p of doc.summary.split("\n\n")) body += para(null, [[p, false, false]]);
    }
    const lists: Array<[string, Doc["decisions"], boolean]> = [["Decisions", doc.decisions, true], ["Actions", doc.actions, false]];
    for (const [heading, list, numbered] of lists) {
      if (!list.length) continue;
      body += para("Heading1", [[heading, false, false]]);
      list.forEach((item, i) => {
        body += para(null, [[numbered ? `${i + 1}. ` : "• ", false, false], [stamp(item.t), false, true], [item.text, false, false]]);
      });
    }
  }
  if (include.transcript && doc.lines.length) {
    body += para("Heading1", [["Transcript", false, false]]);
    for (const l of doc.lines) body += para(null, [[stamp(l.t), false, true], [l.speaker ? `${l.speaker} ` : "", true, false], [l.text, false, false]]);
  }
  body += para(null, [["Written by Skjald.", false, true]]);

  const W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
  const document = `${XML}<w:document ${W}><w:body>${body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr></w:body></w:document>`;
  const styles =
    `${XML}<w:styles ${W}>` +
    '<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Helvetica" w:hAnsi="Helvetica"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120"/></w:pPr></w:pPrDefault></w:docDefaults>' +
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
    '<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:rPr><w:b/><w:sz w:val="40"/></w:rPr></w:style>' +
    '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="320" w:after="120"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/></w:rPr></w:style>' +
    "</w:styles>";
  const parts: Array<[string, string]> = [
    ["[Content_Types].xml", `${XML}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>`],
    ["_rels/.rels", `${XML}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>`],
    ["word/_rels/document.xml.rels", `${XML}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>`],
    ["word/document.xml", document],
    ["word/styles.xml", styles],
  ];
  const enc = new TextEncoder();
  return zip(parts.map(([name, text]) => ({ name, data: enc.encode(text) })));
}
