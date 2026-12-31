#!/bin/sh
# Build + sign with the stable local identity so macOS keeps TCC grants
# (Microphone, Accessibility, Automation) across rebuilds.
set -eu
cd "$(dirname "$0")/.."
cargo build --release
codesign --force --sign "Clara Local Signing" --identifier com.local.clara target/release/clara
launchctl kickstart -k "gui/$(id -u)/com.local.clara"
