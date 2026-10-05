# System Architecture

Skjald is a native SwiftUI app (iPhone and iPad) on a shared Rust core. The core owns the behaviour;
Swift owns the presentation.

## High-Level Architecture Diagram

```mermaid
graph TD
    subgraph "skjald-ios (Swift)"
        A[SwiftUI screens]
        H[Host seams: model generator, cloud uploader]
    end

    subgraph "skjald-ffi"
        F[uniffi bindings]
    end

    subgraph "skjald-core (Rust)"
        R[Recording and audio]
        T[Transcription engines]
        D[(SQLite)]
        O[Outcome and Ask]
        C[Calendar]
        K[Skjald Cloud client]
    end

    A -- generated Swift API --> F
    F --> R
    F --> T
    F --> D
    F --> O
    F --> C
    F --> K
    O -- host traits --> H
    K -- host traits --> H
```

## Component Details

### skjald-ios (Swift)

*   The screens: Home, Recording, Session (Outcome, Transcript, Notes), Ask, Import, Settings, Onboarding.
*   Platform pieces the core cannot own: the Live Activity and Shortcuts, EventKit, StoreKit, the Apple Watch
    companion, and the in-process llama.cpp generator for the built-in model.
*   Pure rules (copy, state, ordering) live in plain Swift files with host-only tests in `skjald-ios/Tests`.

### skjald-ffi

*   Thin wrappers that expose core functions to Swift through uniffi, and generate the Swift API the app compiles in.

### skjald-core (Rust)

*   **Recording and audio:** Capture, mixing and checkpointing of a take.
*   **Transcription engines:** Whisper, Parakeet and (development only) hviske, with voice activity detection,
    speaker diarization and voice prints.
*   **Database:** A local SQLite database for meetings, transcripts, outcomes, quotes and settings.
*   **Outcome and Ask:** Writes the outcome with the built-in model or a configured provider (Ollama, Claude,
    Groq, OpenRouter, an OpenAI-compatible endpoint), and answers questions with citations.
*   **Calendar:** Google, Outlook and Apple Calendar events, merged, with meeting reminders.
*   **Skjald Cloud client:** The optional upload, job poll and account, used only when a person picks Cloud.

### cloud (TypeScript)

*   The optional Skjald Cloud service (transcription and outcome). See `cloud/README.md`.

Build and test commands are in [CLAUDE.md](../CLAUDE.md).
