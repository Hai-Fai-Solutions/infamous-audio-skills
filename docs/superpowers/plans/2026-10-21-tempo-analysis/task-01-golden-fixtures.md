# Task 1 — Golden fixtures from v0.11.0

> Task 1 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) and section 1 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 6, 12 · **Shared files:** none

The yardstick for Tasks 2–5 (T8): a script, run once with librosa 0.11.0 exactly as v0.11.0 called
it (`adapters/analysis/librosa_analysis.py`), writes the clips and their reference outputs. Script,
clips and outputs are committed; nothing in the build runs Python.

**Files:**
- Create: `crates/mir/tests/fixtures/capture.py`
- Create (generated, committed): `crates/mir/tests/fixtures/{click_120,drums_100,ramp_100_130,rehearsal}.wav`,
  the matching `*.golden.json`, `mel_48000.bin`, `stft_sine.json`, `README.md`

**Outputs:**
- `<clip>.golden.json`: `{ "sr": 48000, "hop": 256, "envelope": [f32…], "estimate": f64,
  "beats": [frame…], "beats_double": [frame…] }` — `beats_double` is `beat_track` with
  `start_bpm = 2 × estimate` (the ×2 correction)
- `mel_48000.bin`: librosa's mel filter matrix for `sr=48000, n_fft=2048, n_mels=128`, row-major
  little-endian `f32`, 128 × 1025
- `stft_sine.json`: `{ "sr": 48000, "power": [[f32; 1025]; 4] }` — the first four frames of
  `abs(librosa.stft(y, n_fft=2048, hop_length=256))**2` of a 1 kHz sine at 0.5, 0.2 s

- [ ] **Step 1: Write the script**

```python
"""Captures the goldens of the beat tracker from librosa 0.11.0, as v0.11.0 called it.

Run once from a checkout of tag v0.11.0 (see api-inventory.md section 1):

    uv run --python 3.11 --with librosa==0.11.0 --with numpy --with soundfile \
        python crates/mir/tests/fixtures/capture.py <fixtures dir> [rehearsal.wav]
"""

import json
import sys
from pathlib import Path

import librosa
import numpy as np
import soundfile as sf

SR = 48_000
HOP = 256  # BEAT_HOP of v0.11.0
TIGHTNESS = 300  # ANALYSIS_TIGHTNESS of v0.11.0
SECONDS = 24
RNG = np.random.default_rng(20261021)


def click_track(bpm: float, seconds: float) -> np.ndarray:
    y = np.zeros(int(SR * seconds), dtype=np.float32)
    click = (np.sin(2 * np.pi * 1_500 * np.arange(480) / SR) * np.hanning(480)).astype(np.float32)
    t = 0.25
    while t < seconds - 0.05:
        n = int(t * SR)
        y[n : n + 480] += 0.8 * click
        t += 60.0 / bpm
    return y


def drum_loop(bpm: float, seconds: float) -> np.ndarray:
    y = np.zeros(int(SR * seconds), dtype=np.float32)
    beat = 60.0 / bpm
    kick = np.sin(2 * np.pi * np.cumsum(np.linspace(120, 45, 4_800)) / SR) * np.exp(-np.arange(4_800) / 1_200)
    snare = RNG.normal(0, 1, 4_800) * np.exp(-np.arange(4_800) / 700)
    hat = RNG.normal(0, 1, 960) * np.exp(-np.arange(960) / 150)
    step = 0
    t = 0.1
    while t < seconds - 0.2:
        n = int(t * SR)
        if step % 4 in (0, 2):
            y[n : n + 4_800] += 0.7 * kick[: len(y) - n].astype(np.float32)
        if step % 4 in (1, 3):
            y[n : n + 4_800] += 0.35 * snare[: len(y) - n].astype(np.float32)
        for half in (0.0, 0.5):
            m = int((t + half * beat) * SR)
            y[m : m + 960] += 0.12 * hat[: max(0, len(y) - m)].astype(np.float32)
        t += beat
        step += 1
    return y / max(1.0, float(np.max(np.abs(y))))


def tempo_ramp(start: float, end: float, seconds: float) -> np.ndarray:
    y = np.zeros(int(SR * seconds), dtype=np.float32)
    click = (np.sin(2 * np.pi * 1_200 * np.arange(480) / SR) * np.hanning(480)).astype(np.float32)
    t = 0.25
    while t < seconds - 0.05:
        n = int(t * SR)
        y[n : n + 480] += 0.8 * click
        bpm = start + (end - start) * t / seconds
        t += 60.0 / bpm
    return y


def golden(y: np.ndarray) -> dict:
    envelope = librosa.onset.onset_strength(y=y, sr=SR, hop_length=HOP, aggregate=np.median)
    estimate = float(librosa.feature.tempo(onset_envelope=envelope, sr=SR, hop_length=HOP)[0])
    _, beats = librosa.beat.beat_track(onset_envelope=envelope, sr=SR, hop_length=HOP,
                                       start_bpm=estimate, tightness=TIGHTNESS)
    _, double = librosa.beat.beat_track(onset_envelope=envelope, sr=SR, hop_length=HOP,
                                        start_bpm=2 * estimate, tightness=TIGHTNESS)
    return {
        "sr": SR,
        "hop": HOP,
        "envelope": [float(v) for v in envelope],
        "estimate": estimate,
        "beats": [int(b) for b in beats],
        "beats_double": [int(b) for b in double],
    }


def write(out: Path, name: str, y: np.ndarray) -> None:
    sf.write(out / f"{name}.wav", y, SR, subtype="PCM_16")
    # Read back what was written, so the golden matches the 16-bit file exactly.
    y16, _ = sf.read(out / f"{name}.wav", dtype="float32")
    (out / f"{name}.golden.json").write_text(json.dumps(golden(y16)))


def main() -> None:
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    write(out, "click_120", click_track(120.0, SECONDS))
    write(out, "drums_100", drum_loop(100.0, SECONDS))
    write(out, "ramp_100_130", tempo_ramp(100.0, 130.0, SECONDS))
    if len(sys.argv) > 2:
        data, rate = sf.read(sys.argv[2], dtype="float32", always_2d=True)
        mono = data.mean(axis=1)  # read_mono of v0.11.0
        if rate != SR:
            mono = librosa.resample(mono, orig_sr=rate, target_sr=SR)
        write(out, "rehearsal", mono[: SR * 30].astype(np.float32))
    mel = librosa.filters.mel(sr=SR, n_fft=2048, n_mels=128).astype("<f4")
    (out / "mel_48000.bin").write_bytes(mel.tobytes(order="C"))
    sine = (0.5 * np.sin(2 * np.pi * 1_000 * np.arange(int(0.2 * SR)) / SR)).astype(np.float32)
    power = np.abs(librosa.stft(sine, n_fft=2048, hop_length=HOP)) ** 2
    (out / "stft_sine.json").write_text(json.dumps({"sr": SR, "power": power[:, :4].T.tolist()}))


if __name__ == "__main__":
    main()
```

- [ ] **Step 2: Run it from a v0.11.0 checkout**

```sh
git worktree add /tmp/ia-v0110 v0.11.0
cp crates/mir/tests/fixtures/capture.py /tmp/ia-v0110/capture.py
cd /tmp/ia-v0110 && <the uv command of api-inventory.md> python capture.py \
  <repo>/crates/mir/tests/fixtures <rehearsal excerpt path>
git worktree remove /tmp/ia-v0110
```

Expected: four WAVs (three without the excerpt), four golden JSONs, `mel_48000.bin` (524 288
bytes), `stft_sine.json`. Check by hand: `click_120.golden.json` has an estimate near 120 and about
47 beats 0.5 s apart (`beats[1] - beats[0]` ≈ 94 frames of 256 at 48 kHz); `beats_double` has about
twice as many.

- [ ] **Step 3: Write `fixtures/README.md`**

What each file is, the command that made it (from the inventory), the librosa and numpy versions,
the date, and the rule: **never regenerate with another librosa version** — the goldens describe
v0.11.0's behaviour. Mention that the rehearsal excerpt is the user's recording, committed with
consent.

- [ ] **Step 4: Commit**

The fixtures are about 4–5 MB. Check `.gitattributes`/LFS rules of the repository: if `*.wav` is
routed to LFS, follow that; otherwise commit them normally.

```sh
git add crates/mir/tests/fixtures
git commit -m "test(mir): beat tracking goldens captured from v0.11.0 with librosa 0.11.0"
```
