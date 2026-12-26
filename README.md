# C.L.A.R.A

Command, Logic & Automated Response Agent

Script runs at login, and openWakeWord opens handy whenever the wake word is triggered.

## Run (MacOS)

```sh
git clone https://github.com/losthread/clara
cd clara
python3 -m venv .venv
source .venv/bin/activate
.venv/bin/python script.py
```

First run downloads the base openWakeWord models. Put `clara.onnx` next to the script to switch wake word. Needs mic permission for the terminal and Handy installed in `/Applications`.
