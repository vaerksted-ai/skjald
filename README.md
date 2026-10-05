<div align="center" style="border-bottom: none">
    <h1>
        Skjald
        <br>
        <sub>Privacy-First AI Meeting Assistant</sub>
    </h1>
    <a href="https://github.com/vaerksted-ai/skjald/blob/main/LICENSE.md"><img src="https://img.shields.io/badge/License-MIT-blue" alt="License"></a>
    <br>
    <h3>
    <br>
    Open Source • Privacy-First
    </h3>
    <p align="center">
    <a href="https://vaerksted.ai"><b>Website</b></a>
</p>
</div>

---

## Introduction

Skjald is a privacy-first AI meeting assistant for iPhone and iPad. It records a meeting, transcribes it, and writes up the outcome on the device by default. Nothing leaves the device unless you choose the optional Skjald Cloud plan and set a meeting to process in the cloud, or send an outcome somewhere yourself (see [docs/CLOUD_PRIVACY.md](docs/CLOUD_PRIVACY.md)).

Skjald is based on [Meetily](https://github.com/Zackriya-Solutions/meetily) by [Zackriya Solutions](https://github.com/Zackriya-Solutions), which is released under the MIT License. See [Acknowledgments](#acknowledgments).

## Why Skjald?

- **Privacy first:** Recording, transcription and the write-up run on the device by default. Cloud processing is optional, paid, and off until you choose it.
- **Open models:** Whisper and Parakeet for speech, and a built-in on-device language model for the outcome, instead of a metered API.
- **Works offline:** Once the models are on the device, a meeting needs no connection.
- **Open source:** MIT licensed. Read it, build it, change it.

## Features

- **Record:** Microphone capture with a live Recording screen, a Live Activity on the Lock Screen and Dynamic Island, and Shortcuts to start, stop, send the last outcome, or ask a question.
- **Transcribe on the device:** Whisper (Metal and Core ML) or Parakeet, with voice activity detection and speaker diarization. Voices you name are remembered across meetings; you can turn that off or forget them in Settings.
- **The outcome:** A summary with to-dos, written by the built-in model (llama.cpp running in the app), or by Ollama, Claude, Groq, OpenRouter or your own OpenAI-compatible endpoint.
- **Ask:** Ask a question of one meeting or of everything you have kept; answers cite the lines they come from.
- **Import:** Bring in an existing recording or a transcript, with a choice of model and language.
- **Calendar:** Reminders before meetings from Apple Calendar, Google and Outlook, and a Record button that already knows the meeting and its attendees.
- **Consent and privacy:** Regional consent rules, an erasure tool that scrubs a person's name from stored text, and a delete-everything switch. See [docs/ENCRYPTION.md](docs/ENCRYPTION.md) and [docs/APP_STORE_PRIVACY.md](docs/APP_STORE_PRIVACY.md).
- **Share:** Send to Mail, a webhook, PDF, Word or the clipboard.
- **Apple Watch:** Capture on the wrist and process on the phone (in development; see [docs/DEVICE_TESTING.md](docs/DEVICE_TESTING.md)).
- **Danish:** Danish speech recognition (hviske) exists for development only; its weights are not licensed for a released app.

## Repository layout

| Path | What it is |
|---|---|
| `skjald-core/` | The Rust core: recording, transcription engines, diarization, storage, outcome writing, Ask, calendar, the Skjald Cloud client. |
| `skjald-ffi/` | uniffi bindings that give the app its Swift API. |
| `skjald-ios/` | The SwiftUI app, its Live Activity and Watch targets. |
| `cloud/` | Skjald Cloud, the optional processing service. |
| `site/` | The landing page. |

## Building

You need Rust (with the `aarch64-apple-ios` target), the full Xcode app, `xcodegen` and CMake. The app is built from `skjald-ios/`:

```bash
git clone https://github.com/vaerksted-ai/skjald
cd skjald/skjald-ios
./scripts/build-core.sh debug device     # the Rust core and the Swift bindings
xcodegen generate                         # the Xcode project is generated, not tracked
```

Then open the generated project, pick your signing team, and run. A free Apple ID is enough for a device build. [CLAUDE.md](CLAUDE.md) has the build and test commands in full, with the signing and deployment-target notes.

```bash
cargo test -p skjald-core                 # the core's tests
skjald-ios/scripts/test-plans.sh          # one of the Swift logic tests (one per feature area)
```

## System architecture

The core owns the behaviour and Swift owns the presentation: a feature is a core function, a wrapper in `skjald-ffi`, and a SwiftUI screen. See the [Architecture documentation](docs/architecture.md).

## Contributing

We welcome contributions. If you have a question or a suggestion, open an issue or a pull request. For details, see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT License. Skjald is derived from Meetily (Copyright (c) 2024 Zackriya Solutions) and keeps its original license; see [LICENSE.md](LICENSE.md).

## Acknowledgments

- Skjald is a fork of [Meetily](https://github.com/Zackriya-Solutions/meetily) by [Zackriya Solutions](https://github.com/Zackriya-Solutions). Thank you for building the foundation this project grew from.
- We borrowed some code from [Whisper.cpp](https://github.com/ggerganov/whisper.cpp).
- We borrowed some code from [Screenpipe](https://github.com/mediar-ai/screenpipe).
- We borrowed some code from [transcribe-rs](https://crates.io/crates/transcribe-rs).
- Thanks to **NVIDIA** for developing the **Parakeet** model.
- Thanks to [istupakov](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx) for providing the **ONNX conversion** of the Parakeet model.

## Star History

[![Star History Chart](https://api.star-history.com/chart?repos=vaerksted-ai/skjald&type=date&legend=top-left)](https://www.star-history.com/?repos=vaerksted-ai%2Fskjald&type=date&legend=bottom-right)
