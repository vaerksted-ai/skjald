<div align="center" style="border-bottom: none">
    <h1>
        <img src="frontend/src-tauri/icons/128x128@2x.png" width="128" alt="Skjald" style="border-radius: 10px;" />
        <br>
        Skjald
        <br>
        <sub>Privacy-First AI Meeting Assistant</sub>
    </h1>
    <a href="https://github.com/vaerksted-ai/skjald/releases/"><img src="https://img.shields.io/badge/Pre_Release-Link-brightgreen" alt="Pre-Release"></a>
    <a href="https://github.com/vaerksted-ai/skjald/releases"><img alt="GitHub Repo stars" src="https://img.shields.io/github/stars/vaerksted-ai/skjald?style=flat">
</a>
 <a href="https://github.com/vaerksted-ai/skjald/releases"> <img alt="GitHub Downloads (all assets, all releases)" src="https://img.shields.io/github/downloads/vaerksted-ai/skjald/total?style=plastic"> </a>
    <a href="https://github.com/vaerksted-ai/skjald/releases"><img src="https://img.shields.io/badge/License-MIT-blue" alt="License"></a>
    <a href="https://github.com/vaerksted-ai/skjald/releases"><img src="https://img.shields.io/badge/Supported_OS-macOS,_Windows-white" alt="Supported OS"></a>
    <a href="https://github.com/vaerksted-ai/skjald/releases"><img alt="GitHub Tag" src="https://img.shields.io/github/v/tag/vaerksted-ai/skjald?include_prereleases&color=yellow">
</a>
    <br>
    <h3>
    <br>
    Open Source • Privacy-First • Enterprise-Ready
    </h3>
    <p align="center">
    <a href="https://vaerksted.ai"><b>Website</b></a>
</p>
    <p align="center">

A privacy-first AI meeting assistant that captures, transcribes, and summarizes meetings on your own infrastructure by default, with an optional paid cloud mode. Built by expert AI engineers passionate about data sovereignty and open source solutions. Perfect for enterprises that need advanced meeting intelligence without compromising on privacy, compliance, or control.

</p>

<p align="center">
    <a href="https://youtu.be/6FnhSC_eSz8">View full Demo Video</a>
</p>

</div>

---

> **Skjald PRO Upgrade Offer** - Skjald PRO is available for users who need enhanced accuracy, advanced exports, custom summary workflows, and team-ready features. Use coupon code **LAUNCH20** for **20% off** until the next Skjald Community Edition release. Speaker diarization is also planned for PRO in mid-June. [Explore Skjald PRO →](https://vaerksted.ai/pro/)

---

<details>
<summary>Table of Contents</summary>

- [Introduction](#introduction)
- [Why Skjald?](#why-skjald)
- [Features](#features)
- [Installation](#installation)
- [Key Features in Action](#key-features-in-action)
- [System Architecture](#system-architecture)
- [For Developers](#for-developers)
- [Skjald PRO](#skjald-pro)
- [Contributing](#contributing)
- [License](#license)

</details>

## Introduction

Skjald is a privacy-first AI meeting assistant that runs on your own device by default. It captures your meetings, transcribes them in real-time, and generates summaries, and nothing leaves your device unless you choose the optional Skjald Cloud plan and set a meeting to process in the cloud (see [docs/CLOUD_PRIVACY.md](docs/CLOUD_PRIVACY.md)). This makes it the perfect solution for professionals and enterprises who need to maintain complete control over their sensitive information.

Skjald is based on [Meetily](https://github.com/Zackriya-Solutions/meetily) by [Zackriya Solutions](https://github.com/Zackriya-Solutions), which is released under the MIT License. See [Acknowledgments](#acknowledgments).

Skjald ships as two apps over one Rust core: a **desktop app** (Tauri) for Windows, Linux and macOS, and a **native iPhone and iPad app** (SwiftUI). They share the core in `skjald-core/`.

## Why Skjald?

While there are many meeting transcription tools available, this solution stands out by offering:

- **Privacy First:** Processing happens locally on your device by default. Cloud processing is optional, paid, and off until you choose it.
- **Cost-Effective:** Uses open-source AI models instead of expensive APIs.
- **Flexible:** Works offline and supports multiple meeting platforms.
- **Customizable:** Self-host and modify for your specific needs.

<details>
<summary>The Privacy Problem</summary>

Meeting AI tools create significant privacy and compliance risks across all sectors:

- **$4.4M average cost per data breach** (IBM 2024)
- **€5.88 billion in GDPR fines** issued by 2025
- **400+ unlawful recording cases** filed in California this year

Whether you're a defense consultant, enterprise executive, legal professional, or healthcare provider, your sensitive discussions shouldn't live on servers you don't control. Cloud meeting tools promise convenience but deliver privacy nightmares with unclear data storage practices and potential unauthorized access.

**Skjald solves this:** Complete data sovereignty on your infrastructure, zero vendor lock-in, and full control over your sensitive conversations.

</details>

## Features

- **Local First:** Processing is done on your machine by default. Nothing leaves your computer unless you choose the cloud plan and Cloud for processing, or send an outcome somewhere yourself.
- **Real-time Transcription:** Get a live transcript of your meeting as it happens.
- **AI-Powered Summaries:** Generate summaries of your meetings using powerful language models.
- **Multi-Platform:** The desktop app runs on Windows, Linux and macOS; a native app covers iPhone and iPad.
- **Open Source:** Skjald is open source and free to use.
- **Flexible AI Provider Support:** Choose from Ollama (local), Claude, Groq, OpenRouter, or use your own OpenAI-compatible endpoint.

## Installation

### 🪟 **Windows**

1. Download the latest `x64-setup.exe` from [Releases](https://github.com/vaerksted-ai/skjald/releases/latest)
2. Run the installer

> **Windows compatibility:** The packaged installer uses a Vulkan-enabled Whisper build. It requires an AVX2-capable x64 CPU; AVX-512 is not required. CUDA acceleration requires a source build configured with a compatible NVIDIA CUDA toolchain.

### 🍎 **macOS**

1. Download `skjald_0.4.1_aarch64.dmg` from [Releases](https://github.com/vaerksted-ai/skjald/releases/latest)
2. Open the downloaded `.dmg` file
3. Drag **Skjald** to your Applications folder
4. Open **Skjald** from Applications folder

### 🐧 **Linux**

Build from source following our detailed guides:

- [Building on Linux](docs/building_in_linux.md)
- [General Build Instructions](docs/BUILDING.md)

**Quick start:**

```bash
git clone https://github.com/vaerksted-ai/skjald
cd skjald/frontend
pnpm install --frozen-lockfile
./build-gpu.sh
```

### 📱 **iPhone and iPad**

The native app is built from source for now (no store release is claimed here). You need Rust with the `aarch64-apple-ios` target, the full Xcode app, `xcodegen` and CMake:

```bash
git clone https://github.com/vaerksted-ai/skjald
cd skjald/skjald-ios
./scripts/build-core.sh debug device     # the Rust core and the Swift bindings
xcodegen generate                         # the Xcode project is generated, not tracked
```

Then open the generated project, pick your signing team, and run. A free Apple ID is enough for a device build. [CLAUDE.md](CLAUDE.md) has the details.

## Key Features in Action

### 🎯 Local Transcription

Transcribe meetings entirely on your device using **Whisper** or **Parakeet** models. No cloud required; local is the default.

<p align="center">
    <img src="docs/home.png" width="650" style="border-radius: 10px;" alt="Skjald Demo" />
</p>

### 📥 Import & Enhance `Beta`

Import existing audio files to generate transcripts, or enhance to re-transcribe any recorded meeting with a different model or language, all processed locally.

> Contributed by [Jeremi Joslin](https://github.com/jeremi), improved by [Vishnu P S](https://github.com/p-s-vishnu) and [Mohammed Safvan](https://github.com/mohammedsafvan)

### 🤖 AI-Powered Summaries

Generate meeting summaries with your choice of AI provider. **Ollama** (local) is recommended, with support for Claude, Groq, OpenRouter, and OpenAI.

<p align="center">
    <img src="docs/summary.png" width="650" style="border-radius: 10px;" alt="Summary generation" />
</p>

<p align="center">
    <img src="docs/editor1.png" width="650" style="border-radius: 10px;" alt="Editor Summary generation" />
</p>

### 🔒 Privacy-First Design

Your data stays on your machine by default. Transcription models, recordings, and transcripts are stored locally. If you choose Skjald Cloud for a meeting, that meeting's audio is uploaded to be processed; see [docs/CLOUD_PRIVACY.md](docs/CLOUD_PRIVACY.md).

<p align="center">
    <img src="docs/settings.png" width="650" style="border-radius: 10px;" alt="Local Transcription and storage" />
</p>

### 🌐 Custom OpenAI Endpoint Support

Use your own OpenAI-compatible endpoint for AI summaries. Perfect for organizations with custom AI infrastructure or preferred providers.

<p align="center">
    <img src="docs/custom.png" width="650" style="border-radius: 10px;" alt="Custom OpenAI Endpoint Configuration" />
</p>

### 🎙️ Professional Audio Mixing

Capture microphone and system audio simultaneously with intelligent ducking and clipping prevention.

<p align="center">
    <img src="docs/audio.png" width="650" style="border-radius: 10px;" alt="Device selection" />
</p>

### ⚡ GPU Acceleration

Acceleration depends on the platform and build you use:

- **macOS packages:** Metal and CoreML are enabled automatically.
- **Windows packages:** Whisper is built with Vulkan support.
- **Linux:** Build from source with the acceleration configuration appropriate for your system.

CUDA is available through an appropriately configured NVIDIA source build; the standard Windows installer does not select it automatically.

## System Architecture

Both apps sit on one Rust core (`skjald-core/`). The desktop app is built with [Tauri](https://tauri.app/): a Rust backend and a Next.js frontend in `frontend/`. The iPhone and iPad app is SwiftUI in `skjald-ios/`, reaching the same core through the `skjald-ffi/` bindings. The optional Skjald Cloud service is `cloud/`, and the landing page is `site/`.

For more details, see the [Architecture documentation](docs/architecture.md).

## For Developers

If you want to contribute to Skjald or build the desktop app from source, you'll need to have Rust and Node.js installed (for the iPhone and iPad app, see above). For detailed build instructions, please see the [Building from Source guide](docs/BUILDING.md).

## Skjald Pro

<p align="center">
    <img src="docs/pv2.1.png" width="650" style="border-radius: 10px;" alt="Upcoming version" />
</p>

**Skjald PRO** is a professional-grade solution with enhanced accuracy and advanced features for serious users and teams. Built on a different codebase with superior transcription models and enterprise-ready capabilities.

### Community Thank-You Offer

Skjald Community Edition will remain free and open source. PRO exists for users and teams who want a more advanced meeting workflow, including higher transcription accuracy, custom summary templates, advanced exports, auto-meeting detection, and self-hosted deployment options.

For the community that helped Skjald grow, we are making the upgrade easier: use coupon code **LAUNCH20** for **20% off Skjald PRO** until the next Skjald Community Edition release.

Speaker diarization is planned for mid-June, bringing automatic speaker separation to PRO meetings.

### Key Advantages Over Community Edition:

- **Enhanced Accuracy**: Superior transcription models for professional-grade accuracy
- **Custom Summary Templates**: Tailor summaries to your specific workflow and needs
- **Advanced Export Options**: PDF, DOCX, and Markdown exports with formatting
- **Auto-detect and Join Meetings**: Automatic meeting detection and joining
- **Speaker Identification**: Distinguish between speakers automatically *(Coming Soon)*
- **Chat with Meetings**: AI-powered meeting insights and queries *(Coming Soon)*
- **Calendar Integration**: Seamless integration with your calendar *(Coming Soon)*
- **Self-Hosted Deployment**: Deploy on your own infrastructure for teams
- **GDPR Compliance Built-In**: Privacy by design architecture with complete audit trails
- **Priority Support**: Dedicated support for PRO users

### Who is PRO for?

- **Professionals** who need the highest accuracy for critical meetings
- **Teams and organizations** (2-100 users) requiring self-hosted deployment
- **Power users** who need advanced export formats and custom workflows
- **Compliance-focused organizations** requiring GDPR readiness

> **Note:** Skjald Community Edition remains **free & open source forever** with local transcription, AI summaries, and core features. PRO is a separate professional solution for users who need enhanced accuracy and advanced capabilities.

For organizations needing 100+ users or managed compliance solutions, explore [Skjald Enterprise](https://vaerksted.ai/enterprise/).

**Learn more about pricing and features:** [https://vaerksted.ai/pro/](https://vaerksted.ai/pro/)

## Contributing

We welcome contributions from the community! If you have any questions or suggestions, please open an issue or submit a pull request. Please follow the established project structure and guidelines. For more details, refer to the [CONTRIBUTING.md](CONTRIBUTING.md) file.

Thanks for all the contributions. Our community is what makes this project possible.

## License

MIT License - Feel free to use this project for your own purposes. Skjald is derived from Meetily (Copyright (c) 2024 Zackriya Solutions) and keeps its original license; see [LICENSE.md](LICENSE.md).

## Acknowledgments

- Skjald is a fork of [Meetily](https://github.com/Zackriya-Solutions/meetily) by [Zackriya Solutions](https://github.com/Zackriya-Solutions). Thank you for building the foundation this project grew from.
- We borrowed some code from [Whisper.cpp](https://github.com/ggerganov/whisper.cpp).
- We borrowed some code from [Screenpipe](https://github.com/mediar-ai/screenpipe).
- We borrowed some code from [transcribe-rs](https://crates.io/crates/transcribe-rs).
- Thanks to **NVIDIA** for developing the **Parakeet** model.
- Thanks to [istupakov](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx) for providing the **ONNX conversion** of the Parakeet model.

## Star History

[![Star History Chart](https://api.star-history.com/chart?repos=vaerksted-ai/skjald&type=date&legend=top-left)](https://www.star-history.com/?repos=vaerksted-ai%2Fskjald&type=date&legend=bottom-right)
