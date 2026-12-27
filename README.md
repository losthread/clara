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
- Rust
- Parakeet English 0.6B model
- `transcribe-cli` built from transcribe.cpp, bundled in releases
- [Hermes](https://hermes-agent.nousresearch.com/docs/getting-started/installation) running in a terminal

## Run

```sh
cargo build --release
./target/release/clara
```

## Setup

- Allow microphone access.
- macOS: allow Clara to control Terminal and System Events.
- Linux: install `wl-clipboard` or `xclip`, plus `wtype` or `xdotool` for pasting.
- Windows: no extra setup.

The wake-word model and Parakeet model download automatically if missing.
