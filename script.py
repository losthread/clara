import os
import shutil
import subprocess
import sys
import time
import numpy as np
import pyaudio
import openwakeword
import openwakeword.utils
from openwakeword.model import Model

# Locate Handy binary
HANDY_BIN = shutil.which("handy") or "/Applications/Handy.app/Contents/MacOS/Handy"
if not os.path.exists(HANDY_BIN):
    sys.exit("Handy binary not found; install Handy.app or put `handy` on PATH.")

# Use custom clara.onnx if present, otherwise fall back to built-in hey_jarvis
BASE_DIR = os.path.dirname(os.path.abspath(__file__))
CLARA_MODEL = os.path.join(BASE_DIR, "clara.onnx")

# First run: fetch base feature models (and hey_jarvis) into the package
MODELS_DIR = os.path.join(os.path.dirname(openwakeword.__file__), "resources", "models")
if not os.path.exists(os.path.join(MODELS_DIR, "melspectrogram.onnx")):
    openwakeword.utils.download_models(["hey_jarvis_v0.1"])

if os.path.exists(CLARA_MODEL):
    wakeword_models = [CLARA_MODEL]
    label = "Clara"
else:
    wakeword_models = ["hey_jarvis"]
    label = "Hey Jarvis (drop clara.onnx here to switch to Clara)"

THRESHOLD = 0.5
COOLDOWN_SEC = 2.0

model = Model(wakeword_models=wakeword_models, inference_framework="onnx")

audio = pyaudio.PyAudio()
stream = audio.open(
    rate=16000,
    channels=1,
    format=pyaudio.paInt16,
    input=True,
    frames_per_buffer=1280,
)

print(f"Listening for: {label}")
print(f"Handy binary:  {HANDY_BIN}")
last_trigger = 0.0

try:
    while True:
        data = np.frombuffer(
            stream.read(1280, exception_on_overflow=False), dtype=np.int16
        )
        prediction = model.predict(data)

        for name, score in prediction.items():
            if score > THRESHOLD and (time.time() - last_trigger) > COOLDOWN_SEC:
                print(f"[{time.strftime('%H:%M:%S')}] Detected '{name}' ({score:.2f}) -> toggling Handy")
                subprocess.Popen([HANDY_BIN, "--toggle-transcription"])
                last_trigger = time.time()
except KeyboardInterrupt:
    print("\nStopped.")
finally:
    stream.stop_stream()
    stream.close()
    audio.terminate()
