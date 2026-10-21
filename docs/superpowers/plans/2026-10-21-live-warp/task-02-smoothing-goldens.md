# Task 2 — Smoothing goldens from v0.11.0

> Task 2 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 1, 3, 9 · **Shared files:** none

The yardstick for the Spline method (Task 4): v0.11.0's `smooth_beats()` (SciPy
`UnivariateSpline(index, times, k=3, s=len(times) · 0.012²)`, `domain/beats.py`) applied to
the beats 6a's goldens hold, plus synthetic beat lists. Captured once with the same environment
6a used; committed; Python is never a build dependency.

**Files:**
- Create: `crates/beat-smoothing/tests/fixtures/capture_smoothing.py`
- Create (generated, committed): `crates/beat-smoothing/tests/fixtures/{click_120,drums_100,ramp_100_130,rehearsal,synthetic_drift,synthetic_slips}.smooth.json`, `README.md`

Each `*.smooth.json`: `{ "sr": 48000, "times": [seconds…], "smoothed": [seconds…], "jitter": 0.012 }`.

- [ ] **Step 1: Write the script**

```python
"""Captures v0.11.0's smooth_beats() on the 6a beat goldens and on synthetic beat lists.

Run from a checkout of tag v0.11.0 with the environment of 6a's capture script:

    uv run --python 3.11 --with librosa==0.11.0 --with numpy --with scipy \
        python capture_smoothing.py <6a fixtures dir> <out dir>
"""

import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, "src")
from infamous_audio.domain.beats import TRACKER_JITTER_SECONDS, smooth_beats  # noqa: E402

RNG = np.random.default_rng(20261021)


def write(out: Path, name: str, times: np.ndarray, sr: int = 48_000) -> None:
    smoothed = smooth_beats(times)
    (out / f"{name}.smooth.json").write_text(json.dumps({
        "sr": sr,
        "times": [float(t) for t in times],
        "smoothed": [float(t) for t in smoothed],
        "jitter": TRACKER_JITTER_SECONDS,
    }))


def main() -> None:
    goldens, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    for clip in ["click_120", "drums_100", "ramp_100_130", "rehearsal"]:
        path = goldens / f"{clip}.golden.json"
        if not path.exists():
            continue
        g = json.loads(path.read_text())
        times = np.array(g["beats"], dtype=float) * g["hop"] / g["sr"]
        if len(times) >= 4:
            write(out, clip, times, g["sr"])
    # 200 beats drifting from 118 to 127 BPM with ±12 ms jitter.
    bpm = np.linspace(118, 127, 200)
    true = np.concatenate([[0.5], 0.5 + np.cumsum(60.0 / bpm[:-1])])
    write(out, "synthetic_drift", true + RNG.normal(0, 0.012, true.size))
    # The same with three slips (a beat 120 ms late).
    slipped = true + RNG.normal(0, 0.012, true.size)
    for i in (50, 120, 170):
        slipped[i] += 0.12
    write(out, "synthetic_slips", slipped)


if __name__ == "__main__":
    main()
```

- [ ] **Step 2: Run it from a v0.11.0 checkout**

```sh
git worktree add /tmp/ia-v0110 v0.11.0
cp crates/beat-smoothing/tests/fixtures/capture_smoothing.py /tmp/ia-v0110/
cd /tmp/ia-v0110 && <the uv command of 6a's api-inventory, plus --with scipy> \
  python capture_smoothing.py <repo>/crates/mir/tests/fixtures <repo>/crates/beat-smoothing/tests/fixtures
git worktree remove /tmp/ia-v0110
```

(`crates/beat-smoothing/` may not exist yet if Task 3 has not merged: create the
`tests/fixtures` folder only; Task 3 adds the crate around it.)

- [ ] **Step 3: README**

What each file is, the command, the SciPy version, the date, and the rule: never regenerate with
another SciPy version.

- [ ] **Step 4: Commit**

```sh
git add crates/beat-smoothing/tests/fixtures
git commit -m "test(beat-smoothing): smooth_beats goldens captured from v0.11.0"
```
