import { useState } from "react";
import { buildDoc, clock, outcomeText, safeFileName, speakerLabel, stamp } from "./export/doc";
import { docx } from "./export/docx";
import { pdf } from "./export/pdf";
import { download, DOCX_MIME } from "./download";
import type { SavedSession } from "./types";

type Tab = "summary" | "transcript";

export function SessionView({ session, onBack, onRenamed, onDeleted }: {
  session: SavedSession;
  onBack: () => void;
  onRenamed: (s: SavedSession) => void | Promise<void>;
  onDeleted: () => void | Promise<void>;
}) {
  const [tab, setTab] = useState<Tab>("summary");
  const [note, setNote] = useState<string | null>(null);
  const [title, setTitle] = useState(session.title);
  const o = session.outcome;

  const say = (text: string) => {
    setNote(text);
    setTimeout(() => setNote(null), 4000);
  };
  const file = (ext: string) => `${safeFileName(session.title)}.${ext}`;
  const all = { outcome: true, transcript: true };

  const saveWord = () => {
    try {
      download(docx(buildDoc(session), all), file("docx"), DOCX_MIME);
      say("Word file saved to your Downloads folder.");
    } catch (e) {
      say(`Could not make the Word file: ${e instanceof Error ? e.message : e}`);
    }
  };
  const savePdf = () => {
    try {
      download(pdf(buildDoc(session), all), file("pdf"), "application/pdf");
      say("PDF saved to your Downloads folder.");
    } catch (e) {
      say(`Could not make the PDF: ${e instanceof Error ? e.message : e}`);
    }
  };
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(outcomeText(buildDoc(session)));
      say("Copied.");
    } catch {
      say("The browser would not let us copy. Use Word or PDF instead.");
    }
  };
  const rename = () => {
    const next = title.trim();
    if (next && next !== session.title) void onRenamed({ ...session, title: next });
  };

  return (
    <section className="card">
      <div className="row between">
        <button className="link" onClick={onBack}>← All meetings</button>
        {note && <span className="toast" role="status">{note}</span>}
      </div>
      <input className="titleinput" aria-label="Title" value={title} onChange={(e) => setTitle(e.target.value)} onBlur={rename} onKeyDown={(e) => e.key === "Enter" && (e.currentTarget as HTMLInputElement).blur()} />
      <p className="dim small">{new Date(session.createdAt).toLocaleString("en-GB", { dateStyle: "full", timeStyle: "short" })}{session.durationSeconds ? ` · ${Math.max(1, Math.round(session.durationSeconds / 60))} min` : ""}</p>
      <div className="row">
        <button className="primary" onClick={saveWord}>Word</button>
        <button onClick={savePdf}>PDF</button>
        <button onClick={copy}>Copy</button>
        <span className="spacer" />
        <button className="danger" onClick={() => window.confirm("Delete this meeting from this browser? This cannot be undone.") && void onDeleted()}>Delete</button>
      </div>
      <div className="tabs" role="tablist">
        <button role="tab" aria-selected={tab === "summary"} onClick={() => setTab("summary")}>Summary</button>
        <button role="tab" aria-selected={tab === "transcript"} onClick={() => setTab("transcript")}>Transcript</button>
      </div>
      {tab === "summary" ? (
        <div role="tabpanel">
          {o.sections?.length ? (
            o.sections.map((g, i) => (
              <div key={i} className="block">
                <h3>{g.heading}</h3>
                <ul>{g.items.map((it, j) => <li key={j}><Stamp t={it.t} />{it.text}</li>)}</ul>
              </div>
            ))
          ) : o.summary ? (
            <div className="block">{o.summary.split("\n\n").map((p, i) => <p key={i}>{p}</p>)}</div>
          ) : (
            <p className="dim">No summary was written. The transcript is in the other tab.</p>
          )}
          {o.decisions.length > 0 && (
            <div className="block">
              <h3>Decisions</h3>
              <ol>{o.decisions.map((d, i) => <li key={i}><Stamp t={d.t} />{d.text}</li>)}</ol>
            </div>
          )}
          {o.actions.length > 0 && (
            <div className="block">
              <h3>Actions</h3>
              <ul>{o.actions.map((a, i) => <li key={i}><Stamp t={a.t} />{a.text}{a.owner ? <span className="dim"> ({a.owner})</span> : null}</li>)}</ul>
            </div>
          )}
        </div>
      ) : (
        <div role="tabpanel" className="transcript">
          {session.transcript.length === 0 && <p className="dim">Nothing was heard in this recording.</p>}
          {session.transcript.map((l, i) => (
            <p key={i}>
              <span className="stamp">{clock(l.start)}</span> {l.speaker && <strong>{speakerLabel(l.speaker)} </strong>}
              {l.text}
            </p>
          ))}
        </div>
      )}
    </section>
  );
}

function Stamp({ t }: { t: number | null }) {
  const s = stamp(t).trim();
  return s ? <span className="stamp">{s} </span> : null;
}
