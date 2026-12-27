# C.L.A.R.A

Command, Logic & Automated Response Agent

Script runs at login, and openWakeWord opens handy whenever the wake word is triggered and stops after 4 seconds of inactivity.

## Requirements

- [Handy](https://handy.computer/) installed
- Hermes installed
- Python 3.13+

## Run (macOS)

```sh
uv venv --python 3.13 .venv
uv pip install --python .venv/bin/python -r requirements.txt
.venv/bin/python script.py
```

The script should start by itself when you log in, so you don't have to run it by hand every time.

It downloads the base openWakeWord models. Put `clara.onnx` next to the script to switch wake word. Needs mic permission for the terminal and Handy installed in `/Applications`.

## Hermes output

Transcripts triggered by Clara are pasted into the Hermes CLI session running in Terminal.app instead of the focused app.

Setup:

1. Handy → Settings → Paste Method → **External Script**.
2. Set the script path to this repo's `handy-to-hermes.sh` (Handy stores it in `~/Library/Application Support/com.pais.handy/settings_store.json` as `external_script_path`). Quit Handy before editing that file, then relaunch.
3. Allow Handy to control Terminal when macOS asks.

How it works: Clara touches `~/.cache/clara/last_wake` when it stops recording. `handy-to-hermes.sh` checks that stamp - if it is under 15s old, it brings the Hermes Terminal window forward, pastes the transcript, and hits Return; otherwise it pastes into the focused app like Handy normally does. So the Handy hotkey (fn+F5) still types into whatever has focus.
