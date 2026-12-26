# C.L.A.R.A

Command, Logic & Automated Response Agent

Script runs at login, and openWakeWord opens handy whenever the wake word is triggered and stops after 4 seconds of inactivity.

## Requirements

[Handy](https://handy.computer/) installed
Python 3.13+

## Run (macOS)

```sh
uv venv --python 3.13 .venv
uv pip install --python .venv/bin/python -r requirements.txt
.venv/bin/python script.py
```

The script should start by itself when you log in, so you don't have to run it by hand every time.

It downloads the base openWakeWord models. Put `clara.onnx` next to the script to switch wake word. Needs mic permission for the terminal and Handy installed in `/Applications`.
