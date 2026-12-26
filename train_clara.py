"""Train custom openWakeWord model for "clara" -> ./clara.onnx (CPU, resumable).

Run with .venv-train/bin/python train_clara.py
Data cached in ~/.cache/clara/train. Drop your own "clara" recordings (16k wav)
into ~/.cache/clara/train/mine to add real-voice positives.
"""
import glob
import json
import os
import random
import subprocess
import tarfile
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
import soundfile as sf
import torch
from torch.utils.data import DataLoader, IterableDataset, TensorDataset

import openwakeword
from openwakeword.train import Model
from openwakeword.utils import AudioFeatures

ROOT = Path(__file__).resolve().parent
CACHE = Path.home() / ".cache/clara/train"
SR, WIN = 16000, 32000  # 2 s training window
STEPS = int(os.environ.get("STEPS", "4000"))
VOICES = ["Samantha", "Daniel", "Karen", "Moira", "Tessa", "Rishi",
          "Kathy", "Fred", "Ralph", "Junior", "Albert", "Superstar"]
HARD = ["claire", "clare", "clear", "cara", "clark", "clerk", "clarify",
        "clarity", "declare", "call her", "collar", "clover", "klara",
        "clair", "clear a", "glare a", "clara's"]

rng = np.random.default_rng(0)
F = AudioFeatures(device="cpu")


def say(text, voice, rate, path, sem):
    with sem:
        subprocess.run(["say", "-v", voice, "-r", str(rate), "-o", str(path),
                        "--data-format=LEI16@16000", text], check=True)


def synth(name, texts, reps):
    out = CACHE / name
    out.mkdir(parents=True, exist_ok=True)
    if len(list(out.glob("*.wav"))) >= len(VOICES) * len(texts) * reps:
        return
    from threading import Semaphore
    sem = Semaphore(8)
    tasks = []
    with ThreadPoolExecutor(16) as ex:
        for v in VOICES:
            for t in texts:
                for r in range(reps):
                    p = out / f"{v}_{abs(hash((t, r)))}_{r}.wav"
                    if not p.exists():
                        tasks.append(ex.submit(say, t, v, random.randint(125, 225), p, sem))
        for t in tasks:
            t.result()


def librispeech():
    root = CACHE / "LibriSpeech" / "dev-clean"
    if not root.exists():
        tar = CACHE / "dev-clean.tar.gz"
        urllib.request.urlretrieve("https://www.openslr.org/resources/12/dev-clean.tar.gz", tar)
        with tarfile.open(tar) as f:
            f.extractall(CACHE)
    return sorted(glob.glob(str(root / "*" / "*" / "*.flac")))


def load(path):
    x, sr = sf.read(str(path), dtype="float32")
    assert sr == SR
    return x.mean(axis=1) if x.ndim > 1 else x


def bank(files, n, size):
    return [load(files[i % len(files)])[o:o + size] for i, o in
            ((rng.integers(len(files)), rng.integers(0, 8000)) for _ in range(n))]


def mix_pos(clip, bgs):
    """Place wake word near end of 2s window over background speech/noise (SNR 5-20 dB)."""
    win = np.zeros(WIN, dtype=np.float32)
    if clip.shape[0] > WIN - 1280:
        clip = clip[:WIN - 1280]
    start = WIN - clip.shape[0] - rng.integers(0, 3200)
    win[start:start + clip.shape[0]] = clip
    bg = bgs[rng.integers(len(bgs))]
    bg = np.resize(bg, WIN) * rng.uniform(0.1, 0.4)
    if rng.random() < 0.15:
        bg = np.zeros(WIN) + rng.normal(0, 0.005, WIN)
    return np.clip(win + bg, -1, 1)


def embed(clips):
    x = (np.stack(clips) * 32767).astype(np.int16)
    return F.embed_clips(x, batch_size=128, ncpu=6).astype(np.float32)


def paths(name):
    return sorted(glob.glob(str(CACHE / name / "*.wav")))


def build():
    CACHE.mkdir(parents=True, exist_ok=True)
    synth("pos", ["clara", "Clara."], 25)
    synth("hard", HARD, 3)
    files = librispeech()
    random.Random(0).shuffle(files)
    split = int(len(files) * 0.8)
    train_files, fp_files = files[:split], files[split:]

    if not (CACHE / "feat.npz").exists():
        pos_p, hard_p, mine = paths("pos"), paths("hard"), paths("mine")
        all_pos = pos_p + mine
        rng.shuffle(all_pos)
        bgs = bank(train_files, 600, 8000)

        def pos_feats(ps, n):
            sel = [all_pos[i % len(all_pos)] for i in range(n)]
            return embed([mix_pos(load(p), bgs) for p in sel])

        def hard_feats(n):
            return embed([mix_pos(load(hard_p[i % len(hard_p)]), bgs) for i in range(n)])

        neg_clips = bank(train_files, 2400, WIN)
        print("embedding: positives / hard / real negatives / fp-val ...", flush=True)
        data = dict(
            pos_tr=pos_feats(all_pos, 700), pos_val=pos_feats(all_pos, 150),
            hard_tr=hard_feats(700), hard_val=hard_feats(120),
            neg_tr=embed(neg_clips), neg_val=embed(neg_clips[:300]),
        )
        # held-out real speech frames for false-positive validation (~30 min of audio)
        segs = []
        for p in fp_files[:len(fp_files) // 4]:
            x = load(p)
            if x.shape[0] >= WIN:
                segs.append(x[:WIN * 15])
        frames = embed(segs).reshape(-1, 96)
        data["fp_frames"] = frames
        np.savez(CACHE / "feat.npz", **data)
        print("fp validation hours:", round(len(frames) / 100 / 3600, 3), flush=True)
    return dict(np.load(CACHE / "feat.npz"))


class Iter(IterableDataset):
    def __init__(self, g):
        self.g = g

    def __iter__(self):
        return self.g


def train(f):
    for k, v in f.items():
        np.save(CACHE / f"{k}.npy", v)
    input_shape = (16, 96)
    one = lambda n: [1 for _ in range(n)]
    zero = lambda n: [0 for _ in range(n)]
    class Gen:
        def __init__(self):
            self.data = {k: np.load(CACHE / f"{k}_tr.npy", mmap_mode="r")
                         for k in ("positive", "hard", "negative")}
            self.counts = {k: 0 for k in self.data}

        def __iter__(self):
            return self

        def __next__(self):
            xs, ys = [], []
            for k, arr in self.data.items():
                i = self.counts[k]
                if i + 8 > arr.shape[0]:
                    i = 0
                xs.append(np.array(arr[i:i + 8]))
                self.counts[k] = i + 8
                ys += [1 if k == "positive" else 0] * len(xs[-1])
            return np.vstack(xs), np.array(ys, dtype=np.float32)

    gen = Gen()
    X = DataLoader(Iter(gen), batch_size=None, num_workers=2, prefetch_factor=8)

    def loader(x, y):
        return DataLoader(TensorDataset(torch.from_numpy(x), torch.from_numpy(y)),
                          batch_size=512, shuffle=False)

    X_val = loader(np.vstack((f["pos_val"], f["hard_val"], f["neg_val"])),
                   np.hstack((np.ones(len(f["pos_val"])), np.zeros(len(f["hard_val"]) + len(f["neg_val"])))).astype(np.float32))
    fp_frames = f["fp_frames"]
    fp_windows = np.array([fp_frames[i:i + 16] for i in range(0, len(fp_frames) - 16, 4)])
    fp_hrs = len(fp_frames) / 100 / 3600
    fp_loader = loader(fp_windows, np.zeros(len(fp_windows), dtype=np.float32))

    oww = Model(n_classes=1, input_shape=input_shape, model_type="dnn", layer_dim=32, seconds_per_example=1.28)
    for phase, (steps, lr, neg_w) in enumerate([(STEPS, 1e-4, 500), (STEPS // 10, 1e-5, 1000)]):
        oww.best_models, oww.best_model_scores = [], []
        val_steps = np.linspace(int(steps * 0.7), steps - 1, 12).astype(int)
        oww.train_model(X=X, max_steps=steps, warmup_steps=steps // 5, hold_steps=steps // 3,
                        X_val=X_val, false_positive_val_data=fp_loader,
                        negative_weight_schedule=np.linspace(1, neg_w, steps).tolist(),
                        val_steps=val_steps, lr=lr, val_set_hrs=fp_hrs)
        print(f"phase {phase}: recall={oww.history['val_recall'][-1]:.3f} "
              f"fp/hr={oww.history['val_fp_per_hr'][-1]:.2f}", flush=True)

    scores = oww.best_model_scores
    idx = [i for i, s in enumerate(scores) if s["val_fp_per_hr"] <= 0.5] or list(range(len(scores)))
    best = max(idx, key=lambda i: scores[i]["val_recall"] - 0.005 * min(scores[i]["val_fp_per_hr"], 50))
    print("chosen:", scores[best], flush=True)
    chosen = oww.best_models[best]
    oww.export_model(chosen, "clara", str(ROOT))
    print("wrote", ROOT / "clara.onnx", flush=True)


def smoke():
    from openwakeword.model import Model as M
    for path in [ROOT / "clara.onnx"]:
        if not path.exists():
            continue
        m = M(wakeword_models=[str(path)], inference_framework="onnx")
        name = list(m.models)[0]
        m.reset()
        print("model keys:", list(m.models))
        for w in sorted(glob.glob(str(Path.home() / ".cache/clara/t/*.wav"))):
            x, _ = sf.read(w, dtype="int16")
            m.reset()
            # feed in 1280 chunks, streaming like wake_handy.py
            peak = 0.0
            for i in range(0, len(x), 1280):
                chunk = x[i:i + 1280]
                if len(chunk) < 1280:
                    chunk = np.pad(chunk, (0, 1280 - len(chunk)))
                peak = max(peak, m.predict(chunk)[name])
            print(Path(w).name, "peak", round(float(peak), 3))


if __name__ == "__main__":
    if len(os.sys.argv) > 1 and os.sys.argv[1] == "smoke":
        smoke()
    else:
        train(build())
        smoke()
