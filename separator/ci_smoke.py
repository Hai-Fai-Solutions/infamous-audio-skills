"""Smoke test of a built helper binary, run by the separator release workflow.

    python separator/ci_smoke.py <helper binary> [--models-dir DIR]

Generates a short stereo fixture, fetches the htdemucs weights named in
``separator/models.json`` (verifying size and sha256, exactly as the app's installer
does), runs one real separation through the binary and checks the protocol output:
at least one progress line, exactly one ``done`` line, no ``error`` line, and the four
stem files. Uses only the standard library.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import struct
import subprocess
import sys
import tempfile
import urllib.request
import wave
from pathlib import Path

MODELS_JSON = Path(__file__).resolve().parent / "models.json"
KINDS = ("drums", "bass", "vocals", "other")
SAMPLE_RATE = 44100


def write_fixture(path: Path, seconds: int = 10) -> None:
    """A stereo 44.1 kHz test tone mix as 16-bit PCM."""
    frames = bytearray()
    for n in range(SAMPLE_RATE * seconds):
        t = n / SAMPLE_RATE
        left = 0.3 * math.sin(2 * math.pi * 110 * t) + 0.2 * math.sin(2 * math.pi * 440 * t)
        right = 0.3 * math.sin(2 * math.pi * 110 * t) + 0.2 * math.sin(2 * math.pi * 660 * t)
        frames += struct.pack("<hh", int(left * 32767), int(right * 32767))
    with wave.open(str(path), "wb") as handle:
        handle.setnchannels(2)
        handle.setsampwidth(2)
        handle.setframerate(SAMPLE_RATE)
        handle.writeframes(bytes(frames))


def fetch_model(models_dir: Path, model_id: str = "htdemucs") -> str:
    """Download the model files into ``models_dir/<id>/<revision>/``; return the revision."""
    document = json.loads(MODELS_JSON.read_text())
    for model in document["models"]:
        if model["id"] != model_id:
            continue
        target = models_dir / model["id"] / model["revision"]
        target.mkdir(parents=True, exist_ok=True)
        for item in model["files"]:
            with urllib.request.urlopen(item["url"], timeout=300) as response:
                data = response.read()
            if len(data) != item["size"] or hashlib.sha256(data).hexdigest() != item["sha256"]:
                raise SystemExit(f"{item['name']}: size or sha256 does not match models.json")
            (target / item["name"]).write_bytes(data)
        return str(model["revision"])
    raise SystemExit(f"{model_id} is not in {MODELS_JSON}")


def check_output(stdout: str, out_dir: Path) -> None:
    lines = [json.loads(line) for line in stdout.splitlines() if line.strip()]
    events = [line.get("event") for line in lines]
    if "error" in events:
        raise SystemExit(f"helper reported an error: {lines}")
    if events.count("done") != 1 or events[-1] != "done":
        raise SystemExit(f"expected exactly one trailing done line, got {events}")
    if "progress" not in events:
        raise SystemExit("no progress line was emitted")
    files = lines[-1]["files"]
    if {(f["kind"], f["removed"]) for f in files} != {(k, False) for k in KINDS}:
        raise SystemExit(f"unexpected outputs: {files}")
    for item in files:
        path = Path(item["path"])
        if (
            not path.is_file()
            or path.stat().st_size < 1000
            or path.resolve().parent != out_dir.resolve()
        ):
            raise SystemExit(f"missing or empty output: {path}")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--models-dir", type=Path, help="reuse weights already laid out here")
    args = parser.parse_args(argv)
    with tempfile.TemporaryDirectory() as scratch_name:
        scratch = Path(scratch_name)
        fixture = scratch / "fixture.wav"
        write_fixture(fixture)
        models_dir = args.models_dir or scratch / "models"
        revision = "" if args.models_dir else fetch_model(models_dir)
        if args.models_dir:
            revision = next((models_dir / "htdemucs").iterdir()).name
        out_dir = scratch / "out"
        result = subprocess.run(
            [
                str(args.binary),
                f"--input={fixture}",
                f"--out={out_dir}",
                "--model=htdemucs",
                f"--revision={revision}",
                f"--models-dir={models_dir}",
                "--",
            ],
            capture_output=True,
            text=True,
            timeout=1800,
        )
        sys.stderr.write(result.stderr[-2000:])
        if result.returncode != 0:
            raise SystemExit(f"helper exited {result.returncode}: {result.stdout[-500:]}")
        check_output(result.stdout, out_dir)
    print("smoke test passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
