# C.L.A.R.A

Command, Logic & Automated Response Agent

Clara starts at login. Say "clara" to start recording. Say nothing for a bit to stop. Clara transcribes what you said and pastes it into Hermes.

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
