# C.L.A.R.A

Command, Logic & Automated Response Agent

Clara starts at login. Say "clara" to start recording. Say nothing for a bit to stop. Clara transcribes what you said and pastes it into Hermes.

## Requirements

- macOS
- Python 3.13+
- [Handy](https://handy.computer/) installed with the Parakeet English 0.6B model
- Hermes running in Terminal.app

## Run

```sh
uv venv --python 3.13 .venv
uv pip install --python .venv/bin/python -r requirements.txt
.venv/bin/python script.py
```

## Setup

- Allow microphone access.
- Allow the terminal or python to control Terminal and System Events so Clara can paste.
- Handy's fn+F5 hotkey still works in other apps.

Clara uses Handy only to transcribe. It does not need Handy's paste settings or an external script.
