"""Detected beats stored as a small JSON file, so later steps reuse one analysis."""

from __future__ import annotations

import json
from pathlib import Path

import numpy as np

from infamous_audio.domain.beats import DetectedBeats
from infamous_audio.domain.errors import AudioWorkflowError


class JsonBeatsRepository:
    def save(self, beats: DetectedBeats, path: Path) -> None:
        document = {
            "files": list(beats.files),
            "sample_rate": beats.sample_rate,
            "duration": beats.duration,
            "median_bpm": beats.median_bpm,
            "beats": [round(float(time), 5) for time in beats.times],
        }
        path.write_text(json.dumps(document))

    def load(self, path: Path) -> DetectedBeats:
        try:
            document = json.loads(path.read_text())
            return DetectedBeats(
                files=tuple(document["files"]),
                sample_rate=document["sample_rate"],
                duration=document["duration"],
                times=np.array(document["beats"]),
            )
        except (OSError, KeyError, ValueError) as error:
            raise AudioWorkflowError(f"cannot read beats from {path}: {error}") from error
