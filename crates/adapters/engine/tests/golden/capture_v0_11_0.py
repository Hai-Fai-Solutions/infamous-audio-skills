"""Capture reference outputs from infamous-audio v0.11.0 for the Rust engine's golden tests.

Run from a checkout of tag v0.11.0 (the old package must be importable):

    PYTHONPATH=src uv run --no-project --with numpy --with scipy \
        python capture_v0_11_0.py OUT_DIR

Per case it writes {case}_stem{k}.wav (inputs, float32), {case}_mix.wav (sum of the panned
stems) and {case}_final.wav (after finalize_mix_bus), plus cases.json with the parameters.
"""

import json
import sys
from pathlib import Path

import numpy as np
from scipy.io import wavfile

from infamous_audio.domain.loudness import finalize_mix_bus
from infamous_audio.domain.signal import apply_pan

RATE = 48_000
FRAMES = RATE  # one second


def sine(freq: float, amp: float) -> np.ndarray:
    t = np.arange(FRAMES) / RATE
    return (amp * np.sin(2.0 * np.pi * freq * t)).astype(np.float32)


# Each stem is (channels, pan); channels is a list of 1 (mono) or 2 (stereo) float32 arrays.
CASES = {
    "mono_pan": {
        "stems": [([sine(440, 0.5)], -0.5), ([sine(220, 0.3)], 0.5)],
        "compensate": True,
        "mode": "peak",
        "target_lufs": -23.0,
        "ceiling_db": -1.0,
    },
    "stereo_balance": {
        "stems": [([sine(330, 0.7), sine(550, 0.5)], 0.3), ([sine(110, 0.6)], -0.25)],
        "compensate": True,
        "mode": "peak",
        "target_lufs": -23.0,
        "ceiling_db": -1.0,
    },
    "loudness": {
        "stems": [
            ([sine(440, 0.4)], -1.0),
            ([sine(660, 0.3)], 1.0),
            ([sine(220, 0.25), sine(330, 0.25)], 0.0),
        ],
        "compensate": True,
        "mode": "loudness",
        "target_lufs": -23.0,
        "ceiling_db": -1.0,
    },
    "loudness_clamped": {
        "stems": [([sine(440, 0.5)], -1.0), ([sine(880, 0.5)], 1.0)],
        "compensate": True,
        "mode": "loudness",
        "target_lufs": -3.0,
        "ceiling_db": -1.0,
    },
}


def write_wav(path: Path, samples: np.ndarray) -> None:
    wavfile.write(str(path), RATE, np.ascontiguousarray(samples, dtype=np.float32))


def main(out_dir: Path) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    meta = {}
    for name, case in CASES.items():
        panned = []
        stems_meta = []
        for k, (channels, pan) in enumerate(case["stems"]):
            data = np.column_stack(channels).astype(np.float32)
            write_wav(out_dir / f"{name}_stem{k}.wav", data if data.shape[1] > 1 else data[:, 0])
            panned.append(apply_pan(data, pan, compensate_mono=case["compensate"]))
            stems_meta.append({"channels": len(channels), "pan": pan})
        # Every case contains at least one widened or stereo stem, so the sum is stereo.
        mix = np.zeros((FRAMES, 2), dtype=np.float32)
        for arr in panned:
            mix += arr if arr.shape[1] == 2 else np.repeat(arr, 2, axis=1)
        write_wav(out_dir / f"{name}_mix.wav", mix)
        final = finalize_mix_bus(
            mix,
            RATE,
            mode=case["mode"],
            target_lufs=case["target_lufs"],
            ceiling_db=case["ceiling_db"],
        )
        write_wav(out_dir / f"{name}_final.wav", final)
        meta[name] = {
            "rate": RATE,
            "stems": stems_meta,
            "compensate": case["compensate"],
            "mode": case["mode"],
            "target_lufs": case["target_lufs"],
            "ceiling_db": case["ceiling_db"],
        }
    (out_dir / "cases.json").write_text(json.dumps(meta, indent=2) + "\n")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
