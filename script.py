import json
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
import wave
import zipfile
from array import array

import pyaudio
from vosk import KaldiRecognizer, Model, SetLogLevel

# Locate Handy binary (used headlessly for STT)
HANDY_BIN = shutil.which("handy") or "/Applications/Handy.app/Contents/MacOS/Handy"
if not os.path.exists(HANDY_BIN):
    sys.exit("Handy binary not found; install Handy.app or put `handy` on PATH.")

HANDY_SOUNDS = os.path.join(os.path.dirname(os.path.dirname(os.path.realpath(HANDY_BIN))), "Resources", "resources")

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

PASTE_SCRIPT = """
on run argv
  set targetTTY to item 1 of argv
  tell application "Terminal"
    activate
    repeat with w in windows
      if (tty of selected tab of w) is targetTTY then
        set frontmost of w to true
        exit repeat
      end if
    end repeat
  end tell
  delay 0.15
  tell application "System Events"
    keystroke "v" using command down
    delay 0.1
    key code 36
  end tell
end run
"""


def play_sound(name):
    path = os.path.join(HANDY_SOUNDS, name)
    if os.path.exists(path):
        subprocess.Popen(["afplay", path], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def transcribe(wav_bytes):
    with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as f:
        wav_path = f.name
    try:
        with wave.open(wav_path, "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(16000)
            w.writeframes(wav_bytes)
        proc = subprocess.run(
            [HANDY_BIN, "--transcribe-file", wav_path, "--json"],
            capture_output=True,
            text=True,
            timeout=120,
        )
        if proc.returncode != 0:
            print(f"Transcription failed: {proc.stderr.strip()}", flush=True)
            return ""
        return json.loads(proc.stdout).get("text", "").strip()
    except (OSError, subprocess.SubprocessError, json.JSONDecodeError) as e:
        print(f"Transcription failed: {e}", flush=True)
        return ""
    finally:
        os.unlink(wav_path)


def paste_into_hermes(text):
    prev_clip = subprocess.run(["pbpaste"], capture_output=True).stdout  # ponytail: text clipboard only
    prev_app = subprocess.run(
        ["osascript", "-e", 'tell application "System Events" to get name of first process whose frontmost is true'],
        capture_output=True,
        text=True,
    ).stdout.strip()
    subprocess.run(["pbcopy"], input=text.encode(), check=True)
    activated = False
    try:
        pid = subprocess.run(["pgrep", "-nf", "bin/hermes"], capture_output=True, text=True).stdout.strip()
        if not pid:
            subprocess.run(
                ["osascript", "-e", 'display notification "Hermes not running" with title "Clara"'],
                capture_output=True,
            )
            return
        tty = subprocess.run(["ps", "-o", "tty=", "-p", pid], capture_output=True, text=True).stdout.strip()
        if not tty:
            print("Hermes process has no TTY", flush=True)
            return
        activated = True
        subprocess.run(["osascript", "-", "/dev/" + tty], input=PASTE_SCRIPT, text=True, check=True)
        time.sleep(0.4)
    finally:
        subprocess.run(["pbcopy"], input=prev_clip)
        if activated and prev_app:
            subprocess.run(
                ["osascript", "-e", f'tell application "{prev_app}" to activate'],
                capture_output=True,
            )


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
chunks = []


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
                play_sound("marimba_start.wav")
                last_trigger = now
                recording, speech_seen = True, False
                rec_start = now
                chunks = []
                rec.Reset()
            continue

        # recording: wait for speech, then stop after SILENCE_SEC of quiet
        chunks.append(chunk)
        if level > max(300.0, noise_floor * 3.0):
            speech_seen = True
            last_voice = now
        stop = (
            (speech_seen and now - last_voice >= SILENCE_SEC)
            or (not speech_seen and now - rec_start >= NO_SPEECH_SEC)
            or now - rec_start >= MAX_REC_SEC
        )
        if stop:
            print(f"[{time.strftime('%H:%M:%S')}] Silence -> transcribe", flush=True)
            play_sound("marimba_stop.wav")
            recording, last_trigger = False, now
            rec.Reset()
            if speech_seen:
                text = transcribe(b"".join(chunks))
                if text:
                    print(f"Transcript: {text}", flush=True)
                    paste_into_hermes(text)
            chunks = []
except KeyboardInterrupt:
    print("\nStopped.")
finally:
    stream.stop_stream()
    stream.close()
    audio.terminate()
