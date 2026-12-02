# System Architecture

Skjald ships as two apps over one Rust core:

*   the **Mac app**, built with [Tauri](https://tauri.app/) and a Next.js frontend in `frontend/`. Mac is the only
    released desktop platform. Windows and Linux are planned, with no app and no release yet (see the README), and
    
*   the **native iPhone and iPad app**, written in SwiftUI in `skjald-ios/`.

Shared behaviour (recording, transcription, storage, outcome writing, Ask, calendar, the Skjald Cloud client)
lives in `skjald-core/`; `skjald-ffi/` exposes it to Swift through uniffi.

## High-Level Architecture Diagram

```mermaid
graph TD
    subgraph "Mac app (Tauri)"
        A[Next.js frontend]
        B[Tauri core]
    end

    subgraph "iPhone and iPad app"
        S[SwiftUI screens]
        FFI[skjald-ffi bindings]
    end

    subgraph "skjald-core (Rust)"
        C[Audio engine]
        D[Transcription engine]
        E[(SQLite)]
        F[Outcome and Ask]
    end

    A -- Tauri Commands --> B
    B --> C
    B --> D
    B --> E
    B --> F
    S -- generated Swift API --> FFI
    FFI --> C
    FFI --> D
    FFI --> E
    FFI --> F
```

## Component Details

### Mac frontend (Next.js)

*   Provides the user interface for managing meetings, displaying transcriptions, and configuring the application.
*   Communicates with the Rust core through Tauri's command system.

### Mac backend (Tauri, Rust)

*   **Tauri Core:** Manages the window, handles events, and exposes commands to the frontend.
*   **Audio Engine:** Captures audio from the microphone and system, processes it, and prepares it for transcription.
*   **Transcription Engine:** Uses local speech-to-text models (Whisper or Parakeet) to transcribe the captured audio.
*   **Database:** A local SQLite database that stores meeting metadata, transcripts, and summaries.
*   **Summary Engine:** Generates meeting summaries using various Large Language Models (LLMs), including local models.

### iPhone and iPad app (SwiftUI)

*   The screens (Home, Recording, Session, Ask, Import, Settings, Onboarding) and the platform pieces the core
    cannot own: the Live Activity and Shortcuts, EventKit, StoreKit, the Apple Watch companion, and the in-process
    llama.cpp generator for the built-in model.
*   Pure rules live in plain Swift files with host-only tests in `skjald-ios/Tests`.

### Skjald Cloud (`cloud/`)

*   The optional processing service (TypeScript). See `cloud/README.md`.

Build and test commands are in [CLAUDE.md](../CLAUDE.md).
