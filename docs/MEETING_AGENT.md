# Meeting agent: a Maskin agent that attends a call in your place

Status: **design, nothing built.** Written 2026-10-28 after reading `apps/dev/src/routes/voice-sessions.ts`
and the Apple client in the Maskin repo. Open questions are marked **Q**.

## Constraint: no external services (decided 2026-10-28)

Skjald is privacy-first, so the meeting agent must not send call audio or transcripts to a third party.
This **overrides the vendor choices below** where they conflict:

| Part | Not allowed | Instead |
|---|---|---|
| Joining the call | Recall.ai or any hosted bot API | Self-hosted headless browser (Playwright/Chromium) joining as a guest, using the virtual audio devices below. Attendee is a reference for how, not a dependency. |
| Where the bot runs | Skjald Cloud (its outcome step calls OpenRouter) | **The user's own machine**: the desktop app (Mac, Windows, Linux), or a box they run themselves. Audio goes into the existing local capture, VAD, Whisper/Parakeet, diarization and outcome pipeline. Nothing leaves. |
| Live voice | OpenAI Realtime (what Maskin's voice mode uses today) | Local chain: streaming STT (Whisper/Parakeet from the core) -> local LLM (llama.cpp/Ollama, already in the app) -> local TTS (Piper or Kokoro, to be added) -> bot microphone. |
| Agent brain | Maskin's hosted voice session | Maskin stays the place the agent's identity, mailbox, memory and tools live, but the **in-call turn loop runs locally**. Maskin is reached only for what the agent must do outside the call (tasks, email), and only with text the person's agent chooses to send. **Q:** is Maskin itself acceptable as "external", or is it the user's own system? |

Consequences:
- **The desktop app must be running and the machine awake** at meeting time. No "sends a bot while the
  laptop is closed". A small always-on box (home server, mini PC) running the same headless build fixes
  that without leaving the user's control.
- **Live voice quality is bound by local hardware.** A 1.5 s response needs a GPU or Apple silicon and a
  small model; weaker machines should get Record mode and chat-only replies.
- Maskin's `/voice-sessions` reuse list further down describes the *hosted* path. It stays valid only as
  an opt-in "cloud voice" mode, labelled as sending audio to OpenAI. It is not the default.
- The Skjald Cloud sections (`/v1/bots`, `bots` table) are dropped from v1.

## What it is

A person invites (or forwards an invite to) a Maskin agent that has its own mailbox. The agent accepts,
sends a visible participant into the call, and attends. Two modes on one bot:

| Mode | The bot | Skjald's part | Maskin's part |
|---|---|---|---|
| **Record** | joins, listens, says nothing | capture, transcript, speakers, outcome | receives the meeting through the `skjald` integration |
| **Live** | as Record, and speaks when addressed | same, and the final transcript replaces the live draft | the agent's brain and voice (OpenAI Realtime), tools, memory |

Record ships first. Live is Record plus a voice bridge.

## Flow

```
invite email/calendar ─► Maskin agent (Gmail, Google Calendar integrations)
                              │ accepts, extracts meeting URL, start time, attendees
                              ▼
                  POST /v1/bots  (Skjald Cloud)           { meetingUrl, startAt, displayName,
                              │                             mode, outcomeLanguage, callbackUrl }
                              ▼
                   bot worker joins as "<Name>'s notetaker (AI)"
                              │ mixed audio, active-speaker events
              ┌───────────────┴────────────────────┐
              ▼                                    ▼  (Live only)
   recording ─► existing /v1/jobs pipeline     WebRTC peer ◄─► Maskin POST /voice-sessions
   (cut, transcribe, diarize, outcome)            bridge        + /offer  ─► OpenAI Realtime
              ▼                                                 (tools run server-side in Maskin)
   `skjald` integration: meeting created/updated ─► Maskin object, linked to the agent and invite
```

## Record mode: what is built, what is not

Reuse as is: the job pipeline, word metering, 24 h content purge, push on completion, attendee names
(`calendarAttendees`) to name speakers, the Maskin webhook destination and `skjald` integration events.

New:
1. `POST /v1/bots`, `GET /v1/bots/:id`, `DELETE /v1/bots/:id` (leave and stop). Contract goes in
   `cloud/docs/contract-v4.md`, not v3.
2. A `bots` table (migration in the runtime 300s range) holding status, mode, meeting URL, the job id it
   produced.
3. The joiner. ~~Buy for v1~~ **Superseded by the constraint above: self-hosted headless browser**, behind
   a `Joiner` interface. Joining Meet, Zoom and Teams is a product of its own and breaks often. Start with
   Google Meet only. Audio is routed through a virtual device (BlackHole on Mac, a PulseAudio null sink on
   Linux, VB-Cable on Windows), which the existing capture code can already read as the "system" source.
4. On call end, upload the recording into the ordinary job flow and tag the job `source: "bot"`.

## Live mode: reuse from Maskin

Maskin already provides: the Realtime session setup (instructions from the agent's system prompt and
`buildVoiceInstructions`, the agent's MCP tools, voice, transcription), the server-side tool channel,
transcript persistence at hangup, workspace minute metering. The bot worker is a new **client** of
`/voice-sessions`, in the place of the phone: it creates the session, makes the SDP offer, and bridges
call audio to the peer connection and back.

### Gaps in Maskin (all in Maskin, not here)
1. **Sessions are owned by the reserving human**, with one live call per human. Needs a session owned
   by the agent on a person's behalf (service token or an `initiated_for` field), and concurrent
   meetings per person.
2. **Single caller assumed.** Voice instructions say the caller's identity is in the conversation. A
   meeting has several voices. The worker passes the platform's active-speaker name as a text item
   before each turn; Skjald's diarization fixes labels afterwards.
3. **Turn-taking.** Server VAD answers every pause. Create the response manually (auto response off) and
   let the worker trigger it only when the agent is addressed by name, asked a direct question, or
   invited by the person. Never interrupt. **Q:** can the session config turn auto response off today?
4. **Daily cap.** `VOICE_DAILY_MINUTE_CAP` is 60 minutes per workspace per day: about one meeting. Needs
   a separate meeting budget.
5. **Instructions and skill.** `buildVoiceInstructions` is built around walking one person through
   approvals. Add a meeting variant and a workspace skill (see rules below).

### Rules for the agent in a call
- Say first, and keep in the display name, that it is an AI agent attending for a named person.
- Say the call is being recorded. Where Skjald's region rule is strict (`consent.rs`: Germany), post a
  consent message in chat and leave if anyone objects.
- Never agree to anything binding. Say "I'll pass that to <name>" and create a Maskin task. Anything that
  sends, spends or commits goes through a draft-approval task, as for every other Maskin agent.
- Silent unless addressed. Answer briefly, in the language spoken.
- Do not say something is recorded, sent or created until the tool call succeeded.
- Names and products heard in the call are checked against the contact record before they are used in a
  follow-up (existing `offer-gate-and-name-check`).

## Privacy and copy

This is Skjald Cloud, never "on device". The processing record and privacy sentences must say audio
left the device for bot meetings. Live mode also sends call audio to the Realtime vendor; say so.
`docs/CLOUD_PRIVACY.md` needs a bot section and legal review before this ships. Disclosure that a person
is speaking to an AI is required in some jurisdictions.

## Build order

1. **Spike** (no server changes): a script joins a Meet call through the chosen vendor and bridges audio
   to an existing `/voice-sessions` call with an agent we own. Learn echo, latency and barge-in behavior.
2. Record mode end to end, one Maskin workspace, Meet only.
3. Live transcript to a chat-only agent (text replies in the call chat), no voice risk.
4. Voice, after Maskin gaps 1-5.

## Open questions
- **Q** Is Maskin (the user's own product) inside the privacy boundary, or does "no external services"
  include it? This decides whether the agent's tools and memory are reachable during a call.
- **Q** Host: desktop app only, or also a headless "bot box" build?
- **Q** Local TTS choice and the minimum hardware for Live mode.
- **Q** Does Maskin want agent-owned voice sessions (gap 1) as a general feature or a bot-only path?
- **Q** Who pays for bot minutes: the Skjald Cloud account (words) or the Maskin workspace?
- **Q** Should the person be able to say "send the agent" from the Skjald app on a calendar event?
