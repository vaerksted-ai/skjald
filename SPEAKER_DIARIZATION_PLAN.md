# Speaker Diarization & Attribution — Roadmap

Status: research complete, Phase 0/1 design next. This file is the durable record of
the full plan (research context tends to get compacted out of the conversation before
later phases are reached, so treat this file — not chat history — as the source of truth).

## Why

Two distinct product goals, both currently unimplemented:

1. **Local / in-room meetings**: multiple physical voices on one mixed microphone
   signal. Need to tell "who" (Speaker 1, Speaker 2, ...) said what.
2. **Online/app meetings** (Zoom, Google Meet, Teams): want the *real name and email*
   of whichever participant was speaking, not just a generic label.

Neither exists today. Confirmed via full codebase exploration:

- `whisper-rs` (whisper.cpp bindings) has no diarization capability. The app's
  `WhisperEngine::transcribe` (`frontend/src-tauri/src/whisper_engine/whisper_engine.rs`)
  explicitly disables whisper.cpp's own segment timestamps (`set_no_timestamps(true)`)
  and returns one flat string — no per-segment structure survives.
- Mic and system audio are captured as separate raw streams but are **mixed together
  before VAD segmentation and before Whisper transcription**
  (`frontend/src-tauri/src/audio/pipeline.rs`, `AudioPipeline::run()` — mixing happens
  at `pipeline.rs:826`, mixed audio is what VAD/Whisper see). There is no free
  "mic vs. system" split available at transcription time today; this requires a
  pipeline change (Phase 3 below).
- There is an **unused `speaker TEXT` column** already migrated onto the `transcripts`
  table (`frontend/src-tauri/migrations/20251110000001_add_speaker_field.sql`,
  comment says "'mic' for microphone, 'system' for system audio") — never written or
  read anywhere. Ready-made landing spot to repurpose.
- There is **dead/orphaned code** at `frontend/src-tauri/src/audio/stt.rs` referencing a
  pyannote-based speaker-embedding pipeline wired to `candle-transformers`. It is **not**
  compiled into the app (no `mod` declaration anywhere, and `candle-transformers`,
  `screenpipe_core` etc. are absent from `Cargo.toml`). Research below found this
  candle-based approach traces to a fork of the "screenpipe" project — but screenpipe's
  *actual*, working diarization pipeline was always `ort`/ONNX-based, never candle.
  **Do not try to revive `stt.rs` as-is** — it's not proven-working code, just an
  orphaned rewrite attempt. Treat it as a naming reference only, build fresh.
- **No calendar or meeting-platform (Zoom/Meet/Teams) API integration exists or was
  ever attempted**, in the current app or the archived Python backend.
- System audio capture is full OS-level loopback (Windows WASAPI loopback,
  macOS Core Audio "global tap, excluding no processes") — zero access to which
  app/window audio came from, no participant metadata.
- There's a lightweight `meeting_detector` module that recognizes Zoom/Meet/Teams by
  window title/process name (just to prompt "record this meeting?") — no access to
  anything inside those windows.
- `frontend/src/types/summary.ts` has a vestigial, never-populated `Summary.participants?: string[]`.
- **`PRIVACY_POLICY.md` explicitly states the app does NOT collect participant names or
  contact information.** Pursuing real name/email attribution for other meeting
  participants (not just the local user) requires updating this policy — the user has
  accepted this tradeoff, but the policy update should land in step with whichever
  phase first captures other people's identity data (Phase 4+), not before.
- Summarization prompt construction is trivial to extend: the frontend builds
  `[MM:SS] text` lines joined by newline (`frontend/src/hooks/meeting-details/useSummaryGeneration.ts`,
  `buildSummaryTranscriptPayload`) and the Rust side just wraps that whole string in
  `<transcript_chunks>` tags (`frontend/src-tauri/src/summary/processor.rs:485`). Once
  a speaker label exists on each `Transcript` segment, prepending `Speaker: ` to each
  line requires no backend prompt-building changes.

## Research: voice-diarization engine (ML approach)

Constraints: no Python runtime in the shipped app, must run fully offline, ideally
streaming-capable (app already does live incremental transcription), must coexist with
existing whisper-rs GPU feature flags (`--features cuda`, `--features vulkan`, Metal/CoreML
on macOS), commercially-safe licensing.

**Ruled out:**
- **WhisperX** (github.com/m-bain/whisperx) — confirmed to be pure Python orchestration
  (faster-whisper + wav2vec2 forced alignment + pyannote.audio for diarization). Its own
  diarization contribution is essentially nothing (`diarize.py` just wraps
  `pyannote.audio`'s `Pipeline.from_pretrained`). BSD-2-Clause, but deps include torch,
  torchaudio, transformers, ctranslate2 — no realistic path into a Rust-only shipped
  binary without embedding a Python runtime. Skip entirely.
- **NVIDIA Sortformer** (end-to-end diarization) — v1 (`nvidia/diar_sortformer_4spk-v1`)
  is **CC-BY-NC-4.0, non-commercial** — disqualifying for a shipped product. No ONNX
  export exists (would be a from-scratch reimplementation). Newer streaming v2 licensing
  is in flux (some revisions CC-BY-NC-SA, main branch showed CC-BY-4.0 at research time,
  a v2.1 tagged NVIDIA Open Model License) — re-verify live before ever reconsidering.
- **pyannote's own WeSpeaker embedding model** — does not export to ONNX cleanly (its
  torchaudio fbank frontend isn't traceable; exporting fails with
  "Unsupported value kind: Tensor"). Python-only in practice.
- **`audio/stt.rs`'s candle-transformers approach** — see "Why" section above; not a
  real prior-art resurrection candidate.

**The practical stack — sherpa-onnx:**
- **k2-fsa/sherpa-onnx** ships a first-class offline speaker-diarization pipeline:
  segmentation model → speaker-embedding extractor → clustering (`FastClustering`).
  Apache-2.0 code license.
- **Segmentation**: official ONNX export of `pyannote/segmentation-3.0`
  (`sherpa-onnx-pyannote-segmentation-3-0`). Model itself is MIT (gated behind a free
  HuggingFace signup for contact info — a lead-gen gate, not a legal usage restriction).
  Avoid the alternative `sherpa-onnx-reverb-diarization-v1` segmentation model — it's
  MIT **non-commercial**.
- **Embeddings**: sherpa-onnx supports 3D-Speaker, NeMo TitaNet, and WeSpeaker ONNX
  embedding models interchangeably. Recommend **NVIDIA TitaNet**
  (`nvidia/speakerverification_en_titanet_large`, CC-BY-4.0, ~23M params) — pre-exported
  ONNX already published (`csukuangfj/speaker-embedding-models` on HF: `nemo_en_titanet_large.onnx`
  101MB / `_small.onnx` 40MB). WeSpeaker's ECAPA-TDNN ONNX export
  (`Wespeaker/wespeaker-ecapa-tdnn512-LM`) is a viable alternative.
- Requires 16kHz mono input.
- **GPU**: CUDA (NVIDIA, Linux/Windows), DirectML (Windows, any DX12 GPU — covers
  AMD/Intel, this is the realistic non-NVIDIA Windows path since sherpa-onnx doesn't
  have a Vulkan EP), CoreML exposed as a provider on macOS (likely works, unverified
  specifically for diarization models — treat as a bonus, not a guarantee). CPU-only is
  fine too; these models are small.
- **Streaming**: sherpa-onnx's diarization is **strictly offline/batch** — the binary is
  literally named `sherpa-onnx-offline-speaker-diarization`, needs the full clip up
  front. No incremental/live API. This is a real gap relative to the app's live
  transcription UX (see Phase 1 vs Phase 7 below).
- **Rust bindings**: use the **official k2-fsa `sherpa-onnx` + `sherpa-onnx-sys` crates**
  (published from the sherpa-onnx repo itself, static-linking support). Do **not** use
  `sherpa-rs` (thewh1teagle) — despite a recent-looking release (0.6.8, Oct 2025), its
  own README now states it is "no longer maintained" and points at the official crates.

**Alternative worth a spike but not the primary bet**: `speakrs` / the `avencera/smrze`
app — a more complete native pipeline (real VBx clustering, powerset decoding,
overlap-add, PLDA, native CoreML backend, benchmarked ~7.1% DER at 529x realtime on
CoreML vs. pyannote's own 7.2%@24x). More capable on paper, but a small/experimental
project. sherpa-onnx is the safer primary bet for something being shipped (actively
maintained by the k2-fsa core team, ~70k downloads); revisit `speakrs` only if
sherpa-onnx's accuracy proves insufficient.

**Path to real streaming/live diarization (Phase 7, stretch)**: `diart`
(github.com/juanmc2005/diart, MIT, reference implementation of Coria/Bredin/Ghannay/Rosset,
"Overlap-Aware Low-Latency Online Speaker Diarization," ASRU 2021, arXiv:2109.06483) is
genuinely incremental, not rolling-batch re-clustering: a persistent pool of global
speaker centroids is updated one 5-second window at a time (advanced every ~500ms).
Per step: segmentation gives per-window local speaker activity; a weighted
statistics-pooling embedding is extracted per local speaker (down-weighting
overlapped/low-confidence frames); local embeddings are matched to global centroids via
**cosine distance solved as a Hungarian assignment** (not naive nearest-centroid), with
a "cannot-link" constraint preventing two simultaneously-active local speakers from
collapsing into the same global identity. Three tuned thresholds: `τ_active`
(segmentation activation), `ρ_update` (min speech duration before a centroid update is
allowed), `δ_new` (cosine-distance threshold to spawn a new global speaker). Latency is
tunable 500ms–5s with the *same* models. Only the segmentation/embedding steps need
neural inference (the same ONNX models from Phase 1); the incremental-clustering logic
itself is pure numeric Rust (Hungarian algorithm + cosine similarity + centroid
bookkeeping) — a clean, license-safe port, not a new ML dependency. (diart's author
co-founded pyannoteAI, whose closed-source "Live-1" streaming product, GA July 2026, is
the commercial successor of this same idea — confirming the architecture works in
production, just not available to us as open source beyond the diart reference code.)

## Research: online-meeting real name/email attribution

This is architecturally the harder half, and it's important to understand *why*:
commercial products that get clean speaker attribution (Otter.ai, Fireflies, Recall.ai)
do it by joining meetings as a **cooperating bot/participant** and receiving
identity-tagged audio/events directly from the platform's server infrastructure
(e.g., Recall.ai's real-time `participant_events.speech_on`/`speech_off` webhooks
tagged to a specific participant; Google Meet's Developer-Preview Media API exposing
per-participant CSRC values in RTP headers; Microsoft's Real-time Media Platform with
`ReceiveUnmixedMeetingAudio` per-participant buffers). **Skjald's constraint — fully
local, passive, no platform cooperation, one mixed OS-loopback waveform — is precisely
the hardest of the architectures these vendors support**, by their own account (Recall.ai's
engineering blog explicitly frames their "botless" local-recorder mode as the weakest of
their three supported architectures). This doesn't make the goal unviable — "botless"
competitors (Krisp, Fathom's extension mode, Read.ai's newer "botless" Meet mode) prove
it's shippable — but the signal we correlate against will be inherently noisier than
what a bot gets for free, and the product should present real-name attribution as a
**confidence-scored, easily-correctable label**, never a guarantee.

Three distinct mechanisms, precise about what each can/can't give:

1. **Calendar OAuth (Google Calendar, then Microsoft Graph)** — gives a list of WHO WAS
   INVITED (names + emails) for the calendar event matching the meeting's time window.
   **Cannot** by itself map a specific audio segment to a specific person — it's a
   disambiguation candidate pool only (e.g. "2 invitees, 2 voice clusters → guess",
   or matching a spoken self-introduction against the list).
   - Google: Authorization Code + PKCE via loopback redirect (the old
     copy-paste/out-of-band flow is fully retired). Scope: `calendar.events.readonly`
     (narrower than `calendar.readonly`). Calendar scopes are "sensitive" not
     "restricted" — no paid CASA security assessment required, just standard
     verification (domain ownership, privacy policy, demo video). Unverified apps are
     capped at 100 authorized users and show a scary consent-screen interstitial;
     Google's stated verification SLA is "up to 10 days" but real-world reports range
     to 5+ weeks.
   - Microsoft: Entra app registration as "Mobile and desktop applications", MSAL
     public client, Authorization Code + PKCE, scope `Calendars.Read` (not
     admin-consent-required by default, though individual tenants can tighten this).
     Structural wrinkle: full "Publisher Verified" status requires a Microsoft Partner
     Network account tied to a work/school tenant — **apps registered under a personal
     Microsoft account cannot be publisher-verified at all**. Ship Google first.
   - Both attendee-list responses are patchy: `displayName` is inconsistently populated
     for guests (expect email-only for many), and Google's list can be truncated
     (`attendeesOmitted: true`).

2. **Browser extension reading the DOM/app state** — for browser-tab meetings (Meet,
   Zoom Web, Teams Web). No stable, documented "active speaker" CSS class was found for
   Google Meet — public prior art warns Meet's obfuscated classes "can vanish
   overnight" and recommends targeting semantic selectors (`aria-label`, `data-*`)
   instead. No DOM-scraping precedent found for Zoom Web at all (Zoom's own Video SDK
   has a real `active-speaker` event, but that's only usable if built on Zoom's SDK, not
   reading an arbitrary web tab). **Teams Web has the best prior art**: the open-source
   `JazzPiece/teams-meeting-buddy` avoids CSS scraping entirely by injecting a
   MAIN-world script and walking Teams' **React fiber tree in memory** to read
   speaker + ISO-8601 timestamp data directly from component state — more durable than
   pure CSS-class scraping, still coupled to Teams' internal component shape. Meet
   participant emails are **not** confirmed visible anywhere in the DOM (a Meet
   Community thread shows users asking for this as a missing feature) — if email
   attribution for Meet is needed, that has to come from Calendar/Workspace Admin
   Reports API, not DOM scraping.
   - Manifest V3 mechanics: correct host permissions
     (`https://meet.google.com/*`, `https://*.zoom.us/*`, `https://teams.microsoft.com/*`,
     `https://teams.live.com/*`); background service workers die after ~30s idle
     (mitigate via `chrome.alarms`, an active `chrome.runtime.connect()` port, or
     active WebSocket traffic). **Relay signal to the desktop app via the local REST
     API server the app already ships** (`frontend/src-tauri/src/local_api/`) rather
     than building a separate native-messaging host — needs an explicit
     `http://localhost/*` host permission (a broad `https://*/*` entry does not cover
     plain HTTP) and matching CORS headers for the `chrome-extension://<id>` origin.

3. **OS accessibility APIs (Windows UI Automation / macOS AXUIElement) reading native
   Zoom/Teams desktop app UI** — **no working prior art found for any of the three
   target apps.** Zoom's own dev forum confirms there's no official API for this and
   real Zoom bots instead join via the web client and scrape captions. The one directly
   relevant example found (`Vexa-ai/vexa`, Teams) uses **DOM parsing of the Teams web
   client**, not true OS-level accessibility APIs, and its own GitHub issues document
   exactly the expected failure modes (UI redesign breaks it silently, screen-share
   hides tiles, signal lags real speech) — their own fix is to demote this signal to
   secondary behind audio VAD, i.e. they're moving *away* from trusting it. Chromium
   does expose a full accessibility tree (confirmed, official behavior) so
   Meet-via-browser-accessibility-tree is theoretically viable, but no one has published
   using it for active-speaker detection specifically. **Treat this mechanism as a
   time-boxed research spike, not a committed feature** — it would be genuine new R&D,
   not adaptation of a known technique, and mainstream UI-automation fragility is a
   well-documented industry problem (HfS Research: 70–75% of RPA total cost of
   ownership goes to post-build maintenance, not initial implementation).

**Recommended build order** (cheapest/most stable signal first): Calendar → browser
extension (Teams Web first) → OS-accessibility spike last/optional. Correlate whichever
real-time "who's speaking" signal is available against the locally-diarized voice
clusters by timestamp; fall back to calendar-candidate disambiguation alone when no
real-time signal exists (e.g., native desktop app meetings without an accessibility
win).

## Phased plan

- **Phase 0 — Plumbing.** DB schema: repurpose/extend the unused `speaker` column on
  `transcripts` into a real per-segment speaker-cluster ID; add a `speakers` table
  (id, meeting_id or global, display_name, optional enrolled voiceprint embedding blob).
  Keep mic/system device-type tagging alive far enough through the pipeline to be
  usable at the diarization step, even though the two streams are still mixed for the
  saved recording file.

- **Phase 1 — Local diarization MVP.** Integrate the official k2-fsa `sherpa-onnx` Rust
  crate. Bundle/download `pyannote-segmentation-3.0` + TitaNet ONNX models (mirroring
  the app's existing Whisper-model download-on-demand pattern). Run diarization
  offline/batch after each recording finishes (or per completed chunk). Persist
  generic "Speaker 1 / Speaker 2" labels via the Phase 0 schema. Add a rename UI
  (natural home: alongside the existing editable meeting title in
  `SummaryPanel.tsx` / meeting-details view). Feed labeled segments into the existing
  summarizer — trivial, since `buildSummaryTranscriptPayload` already just joins
  `[MM:SS] text` lines; add `Speaker: ` prefix once the field exists.

- **Phase 2 — Voice enrollment.** Once a user renames "Speaker 1" → "Magnus", persist
  an averaged embedding for that named person. On future meetings, compare new voice
  clusters against all enrolled voiceprints via cosine similarity and auto-suggest the
  matching name. Fully local, no calendar/platform access needed — this is the
  privacy-preserving way to get *real names* for repeat speakers without touching the
  privacy-policy-sensitive territory of Phase 4+.

- **Phase 3 — Online-meeting mic/system split.** Restructure `AudioPipeline` so mic and
  system audio remain separable through diarization (today mixed at `pipeline.rs:826`
  before VAD). "Me" (mic channel) becomes a free, perfectly clean label; run the
  Phase 1 diarization engine on the system-audio channel alone to split "everyone else"
  into individual voices. Combine with Phase 2 enrollment so repeat colleagues get
  real names automatically across meetings too.

- **Phase 4 — Calendar integration.** Google Calendar OAuth (PKCE/loopback) first, then
  Microsoft Graph. Read-only attendee list as a name/email candidate pool per meeting.
  **Update `PRIVACY_POLICY.md` in this same phase** — this is the first phase that
  captures other people's identity data, not just the local user's own voice.

- **Phase 5 — Browser extension.** Teams Web first (best prior art). Relay
  active-speaker + name/email signal via the existing local REST API server
  (`frontend/src-tauri/src/local_api/`), correlated by timestamp against the
  diarized voice clusters to assign real identity with a confidence score. Extend to
  Meet and Zoom Web opportunistically.

- **Phase 6 — OS-accessibility spike.** Time-boxed research only, for native Zoom/Teams
  desktop app coverage. No committed scope or timeline — ship only if the spike
  produces something workable; otherwise those meetings keep calendar-only
  disambiguation.

- **Phase 7 — Streaming diarization (stretch).** Port diart's incremental-clustering
  algorithm (Hungarian assignment + cosine-distance thresholds + cannot-link
  constraints) to Rust on top of the same ONNX models from Phase 1, replacing
  batch-only re-runs with true live "Speaker 2 is talking now" labels during active
  recording — matching the app's existing live-transcript UX.

## Key sources

- pyannote.audio 3.1 pipeline: https://huggingface.co/pyannote/speaker-diarization-3.1
- WeSpeaker ResNet34 embedding (pyannote's default): https://huggingface.co/pyannote/wespeaker-voxceleb-resnet34-LM
- pyannote 4.0 / community-1: https://www.pyannote.ai/blog/community-1
- pyannote ONNX export failure discussion: https://github.com/pyannote/pyannote-audio/discussions/1929
- WhisperX: https://github.com/m-bain/whisperX (license: https://github.com/m-bain/whisperX/blob/main/LICENSE)
- NeMo TitaNet-large: https://huggingface.co/nvidia/speakerverification_en_titanet_large
- Pre-exported TitaNet ONNX: https://huggingface.co/csukuangfj/speaker-embedding-models
- NeMo Sortformer v1 (non-commercial): https://huggingface.co/nvidia/diar_sortformer_4spk-v1
- SpeechBrain ECAPA-TDNN: https://huggingface.co/speechbrain/spkrec-ecapa-voxceleb
- WeSpeaker ECAPA-TDNN ONNX: https://huggingface.co/Wespeaker/wespeaker-ecapa-tdnn512-LM
- sherpa-onnx diarization docs: https://k2-fsa.github.io/sherpa/onnx/speaker-diarization/index.html
- sherpa-onnx models list: https://k2-fsa.github.io/sherpa/onnx/speaker-diarization/models.html
- sherpa-onnx Rust crate: https://docs.rs/sherpa-onnx/latest/sherpa_onnx/
- sherpa-rs (deprecated, points to official crates): https://github.com/thewh1teagle/sherpa-rs
- diart paper: https://arxiv.org/abs/2109.06483
- diart repo: https://github.com/juanmc2005/diart
- pyannoteAI Live-1 (closed-source successor): https://www.pyannote.ai/blog/introducing-live-1-streaming-diarization
- speakrs / smrze: https://github.com/avencera/smrze
- pyannote-rs (ort-based Rust crate): https://github.com/thewh1teagle/pyannote-rs
- native-pyannote-rs (Burn-based fork): https://github.com/RustedBytes/pyannote-rs
- screenpipe (confirms `stt.rs` heritage, ort not candle): https://github.com/screenpipe/screenpipe
- Recall.ai on botless/local recording being their hardest architecture: https://www.recall.ai/blog/how-i-built-a-botless-meeting-recorder-from-scratch
- Recall.ai real-time participant speech webhooks: https://docs.recall.ai/docs/real-time-webhook-endpoints
- Google Meet Media API (CSRC-based participant identification, Developer Preview): https://developers.google.com/workspace/meet/media-api/guides/concepts
- Microsoft Teams real-time media platform: https://learn.microsoft.com/en-us/microsoftteams/platform/bots/calls-and-meetings/real-time-media-concepts
- Google OAuth native-app PKCE flow: https://developers.google.com/identity/protocols/oauth2/native-app
- Google Calendar API events reference: https://developers.google.com/workspace/calendar/api/v3/reference/events
- Microsoft Graph Calendars.Read: https://graphpermissions.merill.net/permission/Calendars.Read
- Teams Web speaker-reading prior art: https://github.com/JazzPiece/teams-meeting-buddy
- Vexa (Teams DOM speaker detection, its own documented failure modes): https://github.com/Vexa-ai/vexa/issues/191
