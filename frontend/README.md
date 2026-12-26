# Skjald - Frontend

A modern desktop application for recording, transcribing, and analyzing meetings with AI assistance. Built with Next.js and Tauri for a native desktop experience.

## Features

- Real-time audio recording from both microphone and system audio
- Live transcription using Whisper ASR (locally running)
- Native desktop integration using Tauri
- Speaker diarization support
- Rich text editor for note-taking
- Privacy-focused: All processing happens locally

## Prerequisites

### For macOS:
- Node.js (v18 or later)
- Rust (latest stable)
- pnpm (v10.34.5)
- [Xcode Command Line Tools](https://developer.apple.com/download/all/?q=xcode)

### For Windows:
- Node.js (v18 or later)
- Rust (latest stable)
- pnpm (v10.34.5)
- Visual Studio Build Tools with C++ development tools
- Windows 10 or later


## Project Structure

```
/frontend
├── src/                   # Next.js frontend code
├── src-tauri/             # Rust backend for Tauri
├── public/                # Static assets
└── package.json           # Project dependencies
```

## Installation

Use `pnpm install --frozen-lockfile` to install the committed dependency set. When intentionally changing dependencies, update and commit `pnpm-lock.yaml`; frozen installation fails when it is out of sync.

### For macOS:

1. Install prerequisites:
   ```bash
   # Install Homebrew if not already installed
   /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
   
   # Install Node.js
   brew install node
   
   # Install Rust
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   
   # Install pnpm
   npm install -g pnpm@10.34.5
   ```

   **Full Xcode is required — Command Line Tools alone are not enough.** The
   `cidre` dependency (Core Audio system capture) runs `xcodebuild` in its build
   script, which ships only with Xcode.app. A CLT-only machine fails partway
   through the Rust compile with:

   ```
   xcode-select: error: tool 'xcodebuild' requires Xcode, but active developer
   directory '/Library/Developer/CommandLineTools' is a command line tools instance
   ```

   Install Xcode.app from the App Store or [Apple's download
   archive](https://developer.apple.com/download/all/), then point the toolchain
   at it and accept the license:

   ```bash
   sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
   sudo xcodebuild -license accept
   xcodebuild -version   # verify
   ```

   On **Intel Macs**, Xcode 26.x is the last supported line (Xcode 27 is Apple
   silicon only) and you must download the **Universal** `.xip` — Apple also
   ships an arm64-only build, which fails on Intel with `bad CPU type in
   executable`.

2. Clone the repository and navigate to the frontend directory:
   ```bash
   git clone https://github.com/vaerksted-ai/skjald
   cd skjald/frontend
   ```
  

3. Install dependencies:
   ```bash
   pnpm install --frozen-lockfile
   ```

   Only needed if you plan to run `pnpm`/`tauri` commands directly. Both
   `clean_run.sh` and `clean_build.sh` start by deleting `node_modules` and
   running `pnpm install` themselves, so running it first is wasted work.

### For Windows:

1. Install prerequisites:
   - Install [Node.js](https://nodejs.org/) (v18 or later)
   - Install [Rust](https://www.rust-lang.org/tools/install)
   - Install pnpm: `npm install -g pnpm@10.34.5`
   - Install [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with C++ development tools

2. Clone the repository and navigate to the frontend directory:
   ```cmd
   git clone https://github.com/vaerksted-ai/skjald
   cd skjald/frontend
   ```

3. Install dependencies:
   ```cmd
   pnpm install --frozen-lockfile
   ```

## Running the App

### For macOS:

Use the provided script to run the app in development mode:
```bash
./clean_run.sh
```

To build a production version:
```bash
./clean_build.sh
```

You can specify the log level (info, debug, trace):
```bash
./clean_run.sh debug
```

### For Windows:

Use the provided script to run the app in development mode:
```cmd
clean_run_windows.bat
```

To build a production version:
```cmd
clean_build_windows.bat
```

You can also use the package scripts directly:
```bash
pnpm run tauri:dev
pnpm run tauri:build
```

## Local Transcription

Current Skjald does not require a separate FastAPI service, Docker backend, or manually started whisper-server process. Local transcription is handled by the Rust/Tauri desktop app.

For build and acceleration details, see:

- [Building from Source](../docs/BUILDING.md)
- [GPU Acceleration](../docs/GPU_ACCELERATION.md)
- [Architecture](../docs/architecture.md)

## Development

### Frontend (Next.js)
- The frontend is built with Next.js and Tailwind CSS
- Source code is in the `src/` directory
- To run only the frontend: `pnpm run dev`

### Backend (Tauri)
- The Rust backend is in the `src-tauri/` directory
- Handles audio capture, file system access, transcription, storage, and native integrations
- To run only the Tauri development server: `pnpm run tauri:dev`

## Troubleshooting

### Common Issues on macOS
- If you encounter permission issues with scripts, make them executable:
  ```bash
  chmod +x clean_run.sh clean_build.sh
  ```
- For microphone access issues, ensure the app has microphone permissions in System Preferences

### Common Issues on Windows
- If you encounter build errors, ensure Visual Studio Build Tools are properly installed
- For audio capture issues, check Windows privacy settings for microphone access
- If the app fails to start, try running Command Prompt as administrator

## Contributing

1. Fork the repository
2. Create your feature branch (`git checkout -b feature/amazing-feature`)
3. Commit your changes (`git commit -m 'Add some amazing feature'`)
4. Push to the branch (`git push origin feature/amazing-feature`)
5. Open a Pull Request

## License

This project is licensed under the PolyForm Noncommercial License 1.0.0; see [LICENSE.md](../LICENSE.md).
