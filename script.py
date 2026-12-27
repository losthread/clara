import json
import math
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.request
import zipfile
from array import array

import pyaudio
from vosk import KaldiRecognizer, Model, SetLogLevel

# Locate Handy binary
HANDY_BIN = shutil.which("handy") or "/Applications/Handy.app/Contents/MacOS/Handy"
if not os.path.exists(HANDY_BIN):
    sys.exit("Handy binary not found; install Handy.app or put `handy` on PATH.")

# Default local Vosk model, grammar-restricted to the wake word "clara"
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

STAMP = os.path.expanduser("~/.cache/clara/last_wake")


def toggle_handy(touch=False):
    """Toggle Handy; touch the stamp only on STOP, right before the transcript is pasted,
    so handy-to-hermes.sh sees a fresh stamp only for Clara-triggered output."""
    if touch:
        os.makedirs(os.path.dirname(STAMP), exist_ok=True)
        open(STAMP, "w").close()
    subprocess.Popen([HANDY_BIN, "--toggle-transcription"])


TRIGGER = re.compile(r"\bclara\b")
COOLDOWN_SEC = 2.0
SILENCE_SEC = 1.5   # stop recording this long after speech ends
NO_SPEECH_SEC = 6.0  # abort if nothing was said after wake word
MAX_REC_SEC = 60.0

print(f"Listening for: Clara (model: {MODEL_DIR})", flush=True)
print(f"Handy binary:  {HANDY_BIN}", flush=True)

recording = False
speech_seen = False
rec_start = last_voice = last_trigger = 0.0
noise_floor = 150.0


def rms(chunk):
    a = array("h")
    a.frombytes(chunk)
    return math.sqrt(sum(v * v for v in a) / len(a))


try:
    while True:
        chunk = stream.read(1280, exception_on_overflow=False)
        level = rms(chunk)
        now = time.time()

        if not recording:
            noise_floor = 0.95 * noise_floor + 0.05 * level
            if not rec.AcceptWaveform(chunk):
                continue
            text = json.loads(rec.Result()).get("text", "")
            if TRIGGER.search(text) and (now - last_trigger) > COOLDOWN_SEC:
                print(f"[{time.strftime('%H:%M:%S')}] Detected 'clara' -> start recording", flush=True)
                toggle_handy()
                last_trigger = now
                recording, speech_seen = True, False
                rec_start = now
                rec.Reset()
            continue

        # recording: wait for speech, then stop Handy after SILENCE_SEC of quiet
        if level > max(300.0, noise_floor * 3.0):
            speech_seen = True
            last_voice = now
        stop = (
            (speech_seen and now - last_voice >= SILENCE_SEC)
            or (not speech_seen and now - rec_start >= NO_SPEECH_SEC)
            or now - rec_start >= MAX_REC_SEC
        )
        if stop:
            print(f"[{time.strftime('%H:%M:%S')}] Silence -> stop recording", flush=True)
            toggle_handy(touch=True)
            recording, last_trigger = False, now
            rec.Reset()
except KeyboardInterrupt:
    print("\nStopped.")
finally:
    stream.stop_stream()
    stream.close()
    audio.terminate()
