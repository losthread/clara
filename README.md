# C.L.A.R.A

Command, Logic & Automated Response Agent

Clara starts at login. Say "clara" to start recording. Say nothing for a bit to stop. Clara transcribes what you said and pastes it into Hermes.

Clara uses Parakeet English 0.6B for much faster and more accurate transcription than the Hermes default transcription model.

## Transcription

Clara uses [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) with the Parakeet English 0.6B model.

Compared with the Hermes default local Whisper model:

- Uses Metal GPU acceleration on Apple Silicon
- Warm transcription is roughly 0.18 seconds
- Higher accuracy for English speech
- Does not need Python or Whisper dependencies

## Requirements

- macOS, Linux, or Windows
- Parakeet English 0.6B model, downloaded automatically
- [Hermes](https://hermes-agent.nousresearch.com/docs/getting-started/installation) running in a terminal

For building from source:

- Rust
- `transcribe-cli` from transcribe.cpp, included in release archives

## Install from a release

Download the archive for your OS and CPU from [GitHub Releases](https://github.com/losthread/clara/releases).

Archives are named `clara-<version>-<os>-<arch>.tar.gz`, for example `clara-v0.1.0-macos-arm64.tar.gz`.

macOS and Linux:

```sh
tar -xzf clara-v0.1.0-macos-arm64.tar.gz
./clara/clara
```

Windows:

```powershell
tar -xzf clara-v0.1.0-windows-x86_64.tar.gz
.\clara\clara.exe
```

The archive contains the Clara binary, `bin/transcribe-cli`, and the sounds.

## Build from source

Cargo does not create the release archive. `cargo build --release` only builds the Clara binary. GitHub Actions packages the `.tar.gz` archives when a `v*` tag is pushed.

```sh
./scripts/build-release.sh
```

The script signs the binary with the local "Clara Local Signing" identity and restarts the launchd agent. Re-signing with a stable identity keeps macOS permission grants across rebuilds. Without it, each rebuild changes the ad-hoc CDHash and macOS re-prompts for Microphone, Accessibility, and Automation.

The repo includes a macOS arm64 `bin/transcribe-cli`. On other platforms build `transcribe-cli` from [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) or use a release archive.

## Setup

- Allow microphone access.
- macOS: allow Clara to control Terminal and System Events.
- Linux: install `wl-clipboard` or `xclip`, plus `wtype` or `xdotool` for pasting.
- Windows: no extra setup.

The wake-word model and Parakeet model download automatically if missing.
