import { useCallback, useEffect, useRef, useState } from "react";
import { CloudApi, CloudError, waitForResult } from "./api";
import { classifyCloudError } from "@frontend/lib/cloudState";
import { resolveServer, saveServer, normalizeServer, hostedServer } from "./config";
import { sessions, tokenStore } from "./store";
import { extensionFor, startRecording, type Recording } from "./recorder";
import { MEETING_LANGUAGES, SUMMARY_LANGUAGES } from "./languages";
import { download } from "./download";
import { SessionView } from "./SessionView";
import type { JobState, SavedSession } from "./types";

const VERSION = "0.1.0";

type Auth = { token: string; email: string | null } | null;

/** What a person sees when something fails, in plain words. */
function explain(e: unknown): string {
  if (e instanceof CloudError) {
    const kind = classifyCloudError(e.message);
    if (kind === "upgrade_required") return "This page is out of date. Reload it (Ctrl+F5) and try again.";
    return e.message;
  }
  return e instanceof Error ? e.message : String(e);
}

const pad = (n: number) => String(Math.floor(n)).padStart(2, "0");
const mmss = (s: number) => `${pad(s / 60)}:${pad(s % 60)}`;

function defaultTitle(): string {
  const d = new Date();
  return `Meeting ${d.toLocaleDateString("en-GB", { day: "numeric", month: "short" })} ${d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}`;
}

export function App() {
  const [server, setServer] = useState<string | null | undefined>(undefined); // undefined: still loading
  const [auth, setAuth] = useState<Auth>(null);
  const [screen, setScreen] = useState<"home" | "settings">("home");
  const [opened, setOpened] = useState<SavedSession | null>(null);

  useEffect(() => {
    void resolveServer().then((s) => {
      setServer(s);
      if (s) setAuth(tokenStore.read(s));
    });
  }, []);

  const api = server ? new CloudApi({ server, token: auth?.token, version: VERSION }) : null;

  const signOut = async () => {
    try {
      await api?.logout();
    } catch {
      // The token is forgotten here either way.
    }
    tokenStore.clear();
    try {
      await sessions.clear();
    } catch {
      // Storage unavailable: nothing was kept to remove.
    }
    setOpened(null);
    setScreen("home");
    setAuth(null);
  };

  if (server === undefined) return <Shell>Loading…</Shell>;

  const header = (
    <header className="bar">
      <button className="brand" onClick={() => { setOpened(null); setScreen("home"); }} aria-label="Skjald home">
        <span className="mark" aria-hidden="true" />
        Skjald
      </button>
      <span className="spacer" />
      {auth && <span className="dim small">{auth.email}</span>}
      <button className="link" onClick={() => setScreen(screen === "settings" ? "home" : "settings")}>Settings</button>
      {auth && <button className="link" onClick={() => window.confirm("Sign out? Meetings saved in this browser are removed, so the next person on this computer sees nothing.") && void signOut()}>Sign out</button>}
    </header>
  );

  if (!server || screen === "settings") {
    return (
      <Shell header={header}>
        <Settings
          server={server}
          onSaved={(s) => {
            setServer(s);
            setAuth(s ? tokenStore.read(s) : null);
            setScreen("home");
          }}
        />
      </Shell>
    );
  }
  if (!auth || !api) {
    return (
      <Shell header={header}>
        <SignIn
          server={server}
          onSignedIn={(a) => {
            tokenStore.write(server, a.token, a.email);
            setAuth(a);
          }}
        />
      </Shell>
    );
  }
  if (opened) {
    return (
      <Shell header={header}>
        <SessionView
          session={opened}
          onBack={() => setOpened(null)}
          onRenamed={async (s) => { await sessions.put(s); setOpened(s); }}
          onDeleted={async () => { await sessions.remove(opened.id); setOpened(null); }}
        />
      </Shell>
    );
  }
  return (
    <Shell header={header}>
      <Home api={api} onOpen={setOpened} onSignedOut={() => { tokenStore.clear(); setAuth(null); }} />
    </Shell>
  );
}

function Shell({ header, children }: { header?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="page">
      {header}
      <main className="main">{children}</main>
    </div>
  );
}

function Settings({ server, onSaved }: { server: string | null; onSaved: (s: string | null) => void }) {
  const [text, setText] = useState(server ?? "");
  const [hosted, setHosted] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => { void hostedServer().then(setHosted); }, []);
  const save = () => {
    const url = normalizeServer(text);
    if (!url) return setError("That is not an address. Write it like https://cloud.example.com");
    saveServer(url);
    onSaved(url);
  };
  return (
    <section className="card narrow">
      <h1>Settings</h1>
      <label htmlFor="server">Skjald Cloud address</label>
      <input id="server" value={text} placeholder="https://cloud.example.com" onChange={(e) => { setText(e.target.value); setError(null); }} onKeyDown={(e) => e.key === "Enter" && save()} />
      {error && <p className="error" role="alert">{error}</p>}
      <p className="dim small">Your recordings and sign-in go to this address, so only use one you trust. It is kept in this browser only.{hosted ? ` The default for this site is ${hosted}.` : ""}</p>
      <div className="row">
        <button className="primary" onClick={save}>Save</button>
        {hosted && <button onClick={() => { saveServer(null); onSaved(hosted); }}>Use the default</button>}
      </div>
    </section>
  );
}

function SignIn({ server, onSignedIn }: { server: string; onSignedIn: (a: { token: string; email: string | null }) => void }) {
  const [email, setEmail] = useState("");
  const [code, setCode] = useState("");
  const [sent, setSent] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const api = new CloudApi({ server, version: VERSION });
  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.emailStart(email.trim());
      setSent(true);
    } catch (e) {
      setError(explain(e));
    } finally {
      setBusy(false);
    }
  };
  const verify = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await api.emailVerify(email.trim(), code.trim());
      onSignedIn({ token: r.token, email: r.account.email ?? email.trim() });
    } catch (e) {
      setError(e instanceof CloudError && e.status === 401 ? "That code is wrong or has expired." : explain(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="card narrow">
      <h1>Sign in</h1>
      {!sent ? (
        <>
          <label htmlFor="email">Work email</label>
          <input id="email" type="email" autoComplete="email" value={email} onChange={(e) => setEmail(e.target.value)} onKeyDown={(e) => e.key === "Enter" && email && start()} />
          <p className="dim small">We email you a 6 digit code. No password.</p>
          <button className="primary" disabled={busy || !email.includes("@")} onClick={start}>Send code</button>
        </>
      ) : (
        <>
          <p>We sent a code to <strong>{email}</strong>. It works for 10 minutes.</p>
          <label htmlFor="code">Code</label>
          <input id="code" inputMode="numeric" autoComplete="one-time-code" maxLength={6} value={code} onChange={(e) => setCode(e.target.value.replace(/\D/g, ""))} onKeyDown={(e) => e.key === "Enter" && code.length === 6 && verify()} />
          <div className="row">
            <button className="primary" disabled={busy || code.length !== 6} onClick={verify}>Sign in</button>
            <button disabled={busy} onClick={() => { setSent(false); setCode(""); setError(null); }}>Use another address</button>
          </div>
        </>
      )}
      {error && <p className="error" role="alert">{error}</p>}
    </section>
  );
}

type Job =
  | { kind: "idle" }
  | { kind: "recording" }
  | { kind: "working"; status: JobState | "uploading"; seconds: number | null; transcribedUntil: number }
  | { kind: "failed"; message: string };

function Home({ api, onOpen, onSignedOut }: { api: CloudApi; onOpen: (s: SavedSession) => void; onSignedOut: () => void }) {
  const [past, setPast] = useState<SavedSession[]>([]);
  const [job, setJob] = useState<Job>({ kind: "idle" });
  const [language, setLanguage] = useState("auto");
  const [summaryLanguage, setSummaryLanguage] = useState("");
  const [title, setTitle] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [tick, setTick] = useState(0);
  const [level, setLevel] = useState(0);
  const [paused, setPaused] = useState(false);
  const rec = useRef<Recording | null>(null);
  const abort = useRef<AbortController | null>(null);
  const lastAudio = useRef<{ blob: Blob; name: string; seconds: number | null } | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  const reload = useCallback(() => void sessions.list().then(setPast).catch(() => setPast([])), []);
  useEffect(reload, [reload]);

  // Clock and level meter while recording.
  useEffect(() => {
    if (job.kind !== "recording") return;
    const t = setInterval(() => {
      setTick(rec.current?.elapsed() ?? 0);
      setLevel(rec.current?.level() ?? 0);
    }, 200);
    return () => clearInterval(t);
  }, [job.kind]);

  // A closed tab loses a recording that has not been sent: say so before it happens.
  useEffect(() => {
    if (job.kind === "idle" || job.kind === "failed") return;
    const warn = (e: BeforeUnloadEvent) => { e.preventDefault(); e.returnValue = ""; };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [job.kind]);

  const send = useCallback(async (blob: Blob, name: string, seconds: number | null, chosenTitle: string) => {
    lastAudio.current = { blob, name, seconds };
    const ctl = new AbortController();
    abort.current = ctl;
    setJob({ kind: "working", status: "uploading", seconds, transcribedUntil: 0 });
    let id: string | null = null;
    try {
      id = await api.submit(blob, name, { language, summaryLanguage: summaryLanguage || undefined }, ctl.signal);
      const result = await waitForResult(api, id, (p) => setJob({ kind: "working", status: p.status, seconds, transcribedUntil: p.transcribedUntil }), ctl.signal);
      const saved: SavedSession = {
        id,
        title: chosenTitle || defaultTitle(),
        createdAt: new Date().toISOString(),
        durationSeconds: seconds ?? (result.transcript.length ? Math.max(...result.transcript.map((l) => l.end)) : null),
        language,
        transcript: result.transcript,
        outcome: result.outcome,
      };
      await sessions.put(saved);
      // The Cloud copy is no longer needed: delete it now instead of waiting 24 hours.
      void api.remove(id).catch(() => undefined);
      lastAudio.current = null;
      setJob({ kind: "idle" });
      setTitle("");
      reload();
      onOpen(saved);
    } catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") {
        // Stop the work on the server too, so nothing is transcribed (or counted) for a recording nobody wants.
        if (id) void api.remove(id).catch(() => undefined);
        setJob({ kind: "idle" });
        return;
      }
      if (e instanceof CloudError && e.status === 401) return onSignedOut();
      setJob({ kind: "failed", message: explain(e) });
    }
  }, [api, language, summaryLanguage, onOpen, onSignedOut, reload]);

  const begin = async () => {
    setError(null);
    try {
      rec.current = await startRecording();
      setPaused(false);
      setJob({ kind: "recording" });
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  const finish = async () => {
    const r = rec.current;
    if (!r) return;
    rec.current = null;
    const take = await r.stop();
    await send(take.blob, `recording.${extensionFor(take.mime)}`, take.seconds, title.trim());
  };
  const cancelRecording = () => {
    rec.current?.discard();
    rec.current = null;
    setJob({ kind: "idle" });
  };
  const pickFile = async (file: File | undefined) => {
    if (!file) return;
    if (!/^(audio|video)\//.test(file.type) && !/\.(mp3|m4a|wav|webm|ogg|mp4|aac|flac)$/i.test(file.name)) {
      return setError("Choose an audio file (mp3, m4a, wav, webm, ogg).");
    }
    setError(null);
    await send(file, file.name, null, title.trim() || file.name.replace(/\.[^.]+$/, ""));
  };

  if (job.kind === "recording") {
    return (
      <section className="card center">
        <p className={paused ? "pill" : "pill live"}>{paused ? "Paused" : "Recording"}</p>
        <p className="clock" role="timer" aria-label="Recording time">{mmss(tick)}</p>
        <div className="meter" aria-hidden="true"><span style={{ width: `${Math.round(level * 100)}%` }} /></div>
        <p className="dim small">The microphone is on. Tell everyone in the room that you are recording.</p>
        <div className="row center">
          <button className="primary big" onClick={finish}>Stop and make notes</button>
          <button onClick={() => { if (paused) { rec.current?.resume(); setPaused(false); } else { rec.current?.pause(); setPaused(true); } }}>{paused ? "Resume" : "Pause"}</button>
          <button className="danger" onClick={() => window.confirm("Throw this recording away?") && cancelRecording()}>Discard</button>
        </div>
      </section>
    );
  }

  if (job.kind === "working") {
    const label = { uploading: "Sending the recording", queued: "Waiting in line", transcribing: "Writing down what was said", writing: "Writing the summary", done: "Done", failed: "Failed", cancelled: "Cancelled" }[job.status];
    return (
      <section className="card center" aria-live="polite">
        <p className="pill live">{label}…</p>
        {job.seconds && job.status === "transcribing" && <p className="dim">{mmss(Math.min(job.transcribedUntil, job.seconds))} of {mmss(job.seconds)}</p>}
        <p className="dim small">Keep this page open. The recording is deleted from the server as soon as it has been written down.</p>
        <button onClick={() => abort.current?.abort()}>Cancel</button>
      </section>
    );
  }

  if (job.kind === "failed") {
    const kept = lastAudio.current;
    return (
      <section className="card center">
        <h1>That did not work</h1>
        <p className="error" role="alert">{job.message}</p>
        <div className="row center">
          {kept && <button className="primary" onClick={() => void send(kept.blob, kept.name, kept.seconds, title.trim())}>Try again</button>}
          {kept && <button onClick={() => download(kept.blob, kept.name, kept.blob.type)}>Save the recording to this computer</button>}
          <button onClick={() => { lastAudio.current = null; setJob({ kind: "idle" }); }}>Close</button>
        </div>
      </section>
    );
  }

  return (
    <>
      <section className="card">
        <h1>New meeting</h1>
        <div className="grid">
          <div>
            <label htmlFor="title">Title (optional)</label>
            <input id="title" value={title} placeholder={defaultTitle()} onChange={(e) => setTitle(e.target.value)} />
          </div>
          <div>
            <label htmlFor="lang">Language spoken</label>
            <select id="lang" value={language} onChange={(e) => setLanguage(e.target.value)}>
              {MEETING_LANGUAGES.map((l) => <option key={l.code} value={l.code}>{l.label}</option>)}
            </select>
          </div>
          <div>
            <label htmlFor="slang">Write the summary in</label>
            <select id="slang" value={summaryLanguage} onChange={(e) => setSummaryLanguage(e.target.value)}>
              {SUMMARY_LANGUAGES.map((l) => <option key={l.value} value={l.value}>{l.label}</option>)}
            </select>
          </div>
        </div>
        <div className="row">
          <button className="primary big" onClick={begin}>Record</button>
          <button className="big" onClick={() => fileInput.current?.click()}>Upload a recording</button>
          <input ref={fileInput} type="file" accept="audio/*,video/mp4,.m4a,.mp3,.wav,.webm,.ogg,.aac,.flac" hidden onChange={(e) => { void pickFile(e.target.files?.[0]); e.target.value = ""; }} />
        </div>
        {error && <p className="error" role="alert">{error}</p>}
        <p className="dim small">The recording is sent to Skjald Cloud, written down, and deleted from the server when that is done. The words stay in this browser only.</p>
      </section>
      <section className="card">
        <h2>Your meetings</h2>
        {past.length === 0 ? (
          <p className="dim">Nothing here yet. Record a meeting to see it.</p>
        ) : (
          <ul className="list">
            {past.map((s) => (
              <li key={s.id}>
                <button className="rowbtn" onClick={() => onOpen(s)}>
                  <strong>{s.title}</strong>
                  <span className="dim small">{new Date(s.createdAt).toLocaleString("en-GB", { dateStyle: "medium", timeStyle: "short" })}{s.durationSeconds ? ` · ${Math.max(1, Math.round(s.durationSeconds / 60))} min` : ""}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
    </>
  );
}
