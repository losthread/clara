import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.request
import zipfile

import pyaudio
from vosk import KaldiRecognizer, Model, SetLogLevel

# Locate Handy binary
HANDY_BIN = shutil.which("handy") or "/Applications/Handy.app/Contents/MacOS/Handy"
if not os.path.exists(HANDY_BIN):
    sys.exit("Handy binary not found; install Handy.app or put `handy` on PATH.")

# Default local Vosk model, restricted to the wake word "clara"
MODEL_DIR = os.path.expanduser("~/.cache/clara/vosk-model-small-en-us-0.15")
if not os.path.isdir(MODEL_DIR):
    os.makedirs(os.path.dirname(MODEL_DIR), exist_ok=True)
    print("Downloading local wake-word model (~40 MB)...", flush=True)
    zip_path = MODEL_DIR + ".zip"
    urllib.request.urlretrieve(
        "https://alphacephei.com/vosk/models/vosk-model-small-en-us-0.15.zip", zip_path
    )
    zipfile.ZipFile(zip_path).extractall(os.path.dirname(MODEL_DIR))
    os.remove(zip_path)

SetLogLevel(-1)
rec = KaldiRecognizer(Model(MODEL_DIR), 16000, json.dumps(["clara", "[unk]"]))

audio = pyaudio.PyAudio()
stream = audio.open(
    rate=16000,
    channels=1,
    format=pyaudio.paInt16,
    input=True,
    frames_per_buffer=1280,
)

TRIGGER = re.compile(r"\bclara\b")
COOLDOWN_SEC = 2.0
print(f"Listening for: Clara (model: {MODEL_DIR})", flush=True)
print(f"Handy binary:  {HANDY_BIN}", flush=True)
last_trigger = 0.0

try:
    while True:
        chunk = stream.read(1280, exception_on_overflow=False)

        if not rec.AcceptWaveform(chunk):
            continue
        text = json.loads(rec.Result()).get("text", "")

        if TRIGGER.search(text) and (time.time() - last_trigger) > COOLDOWN_SEC:
            print(f"[{time.strftime('%H:%M:%S')}] Detected 'clara' -> toggling Handy", flush=True)
            subprocess.Popen([HANDY_BIN, "--toggle-transcription"])
            last_trigger = time.time()
            rec.Reset()
except KeyboardInterrupt:
    print("\nStopped.")
finally:
    stream.stop_stream()
    stream.close()
    audio.terminate()
